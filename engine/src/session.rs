//! 녹음 한 번(시작부터 정지까지)의 스트리밍 처리.

use verbatim_core::{
    audio::{AudioBuffer, level, samples_to_ms},
    ipc::Level,
    vad::{VadConfig, VadEvent, VadSegmenter, ms_to_samples},
};

use crate::{
    Result,
    asr::AsrOptions,
    vad::Vad,
    worker::{AsrWorker, Link},
};

/// 앞 구간의 끝과 지금 구간의 시작 사이가 이보다 길면 앞 구간을 함께 듣지 않는다.
const NEAR_MS: u32 = 3_000;

/// 녹음을 처리하면서 생기는 일. 구간 번호는 앱 전체에서 겹치지 않는다.
#[derive(Debug)]
pub enum SessionEvent {
    /// 입력 조각 하나를 처리했다.
    Audio(Level),
    /// 말소리가 시작됐다. `at`은 구간의 첫 샘플이 이 녹음의 입력에서 있는 자리다.
    Started { id: i32, at: u64 },
    /// VAD가 구간을 닫아 전사 대기열에 넣는다. `language`는 전사를 요청하는 언어.
    Closed { id: i32, audio_ms: u64, language: Option<String> },
    /// 너무 짧은 소리라 버렸다.
    Discarded(i32),
}

/// 전사를 요청할 때마다 읽는 값.
pub struct Wishes {
    pub options: AsrOptions,
    /// 중간 결과를 뽑을지 여부.
    pub partials: bool,
}

/// 오디오 조각을 받을 때마다 VAD로 음성 확률을 구하고, [`VadSegmenter`]가 구간을 닫으면 그 구간을 [`AsrWorker`]에
/// final로 넘긴다. 구간이 열려 있는 동안에는 구간의 시작부터 지금까지의 오디오를 partial로 넘긴다.
pub struct DictationSession<'a, E> {
    vad: &'a mut Vad,
    worker: &'a AsrWorker,
    /// 녹음 도중에 바꾼 설정은 다음 요청부터 적용된다.
    wishes: &'a dyn Fn() -> Wishes,
    on_event: E,
    buffer: AudioBuffer,
    segmenter: VadSegmenter,
    /// 열려 있거나 마지막으로 연 구간의 번호.
    id: i32,
    next_id: i32,
    /// 마지막으로 닫은 구간의 번호와 끝의 위치.
    closed: Option<(i32, u64)>,
    /// 지금 구간이 앞 구간과 어떻게 이어지는지.
    link: Link,
    /// 침묵하는 동안 남겨 두는 샘플 수. 말이 시작되면 그 앞부분까지 구간에 넣는다.
    idle_keep: u64,
    /// 이 구간에서 마지막으로 중간 결과를 요청한 자리. 없으면 구간의 시작이다.
    last_partial_at: u64,
    /// 앞 구간까지 쳐서 마지막으로 중간 결과를 요청한 자리.
    any_partial_at: u64,
    /// 받아쓰기가 이만큼(ms) 이어지면 중간 결과를 드물게 뽑는다.
    eases_after: Option<u64>,
}

impl<'a, E: FnMut(SessionEvent)> DictationSession<'a, E> {
    /// `first_id`는 이 녹음의 첫 구간에 붙일 번호다.
    pub fn new(
        vad: &'a mut Vad,
        config: &VadConfig,
        worker: &'a AsrWorker,
        wishes: &'a dyn Fn() -> Wishes,
        first_id: i32,
        on_event: E,
    ) -> Self {
        vad.reset(config.whispers);
        worker.dictation_ended(false);
        let config = VadConfig { frame_samples: vad.frame_samples(), ..*config };
        Self {
            idle_keep: ms_to_samples(config.pre_roll_ms) + Vad::LEAD,
            segmenter: VadSegmenter::new(&config),
            buffer: AudioBuffer::default(),
            vad,
            worker,
            wishes,
            on_event,
            id: first_id,
            next_id: first_id,
            closed: None,
            link: Link::default(),
            last_partial_at: 0,
            any_partial_at: 0,
            eases_after: None,
        }
    }

    /// 받아쓰기가 `after_ms`보다 오래 이어지면 중간 결과를 드물게 뽑는다. 언어가 자동이면 중간 결과는 그대로 둔다.
    pub fn ease(&mut self, after_ms: u64) {
        self.eases_after = Some(after_ms);
    }

    /// 다음에 여는 구간부터 `id`보다 작은 번호를 쓰지 않는다. 열려 있는 구간의 번호는 그대로다.
    pub fn skip_to(&mut self, id: i32) {
        self.next_id = self.next_id.max(id);
        // 다른 입력란으로 옮겼다.
        self.closed = None;
    }

    /// 말하는 중인지 여부. 말끝까지 들어왔으면 false.
    pub fn talking(&self) -> bool {
        self.segmenter.talking()
    }

    pub fn feed(&mut self, chunk: &[f32]) -> Result<()> {
        self.buffer.append(chunk);
        for prob in self.vad.feed(chunk)? {
            for event in self.segmenter.accept(prob) {
                self.on_vad(event);
            }
        }
        let db = level::to_db(level::peak(chunk));
        (self.on_event)(SessionEvent::Audio(Level { db, voice: self.segmenter.in_speech() }));
        match self.segmenter.current() {
            Some((_, start)) => self.offer_partial(start),
            None => self.buffer.drop_before(self.buffer.end_sample().saturating_sub(self.idle_keep)),
        }
        Ok(())
    }

    /// 입력이 끝났을 때(정지 또는 파일의 끝) 부른다. 열려 있는 구간을 닫아 전사 대기열에 넣고, 다음 녹음의 첫 구간에
    /// 붙일 번호를 돌려준다.
    pub fn finish(mut self) -> i32 {
        if let Some(event) = self.segmenter.flush(self.buffer.end_sample()) {
            self.on_vad(event);
        }
        self.worker.dictation_ended(true);
        self.next_id
    }

    fn on_vad(&mut self, event: VadEvent) {
        match event {
            VadEvent::Start { start, follows, .. } => {
                let near = self.closed.filter(|(_, end)| start.saturating_sub(*end) <= ms_to_samples(NEAR_MS));
                let id = |closed: Option<(i32, u64)>| closed.map(|(id, _)| id);
                self.link = Link { follows: id(self.closed.filter(|_| follows)), near: id(near), lead: 0 };
                (self.id, self.next_id) = (self.next_id, self.next_id + 1);
                self.vad.open();
                self.last_partial_at = start;
                self.worker.speech_started();
                (self.on_event)(SessionEvent::Started { id: self.id, at: start });
            }
            // 속삭임은 드문드문 찾아져 짧게 끝나도, 앞에 붙인 소리에 말이 있을 수 있다.
            VadEvent::Discard { .. } if !self.vad.whispering() => {
                self.worker.speech_dropped();
                (self.on_event)(SessionEvent::Discarded(self.id));
            }
            VadEvent::End { start, end, .. } | VadEvent::Discard { start, end, .. } => {
                let id = self.id;
                let pcm = self.hear(start, end);
                self.buffer.drop_before(end);
                let options = (self.wishes)().options;
                let (audio_ms, language) = (samples_to_ms(pcm.len() - self.link.lead), options.language.clone());
                (self.on_event)(SessionEvent::Closed { id, audio_ms, language });
                self.worker.submit_final(id, self.link, pcm, options);
                self.closed = Some((id, end));
            }
        }
    }

    /// 구간의 음성. 속삭임이면 앞 구간이 끝난 뒤의 소리를 [`LEAD_MS`]까지 앞에 붙인다.
    fn hear(&mut self, start: u64, end: u64) -> Vec<f32> {
        let closed = self.closed.map_or(0, |(_, end)| end);
        let pcm = self.buffer.copy_range(self.vad.hears_from(start, end).max(closed).min(start), end);
        // 짧은 속삭임이 이어지면 구간의 앞쪽이 앞 구간과 겹쳐 그만큼 짧다.
        self.link.lead = pcm.len().saturating_sub((end - start) as usize);
        pcm
    }

    fn is_long(&self, now: u64) -> bool {
        self.eases_after.is_some_and(|after_ms| samples_to_ms(now as usize) >= after_ms)
    }

    fn offer_partial(&mut self, start: u64) {
        let now = self.buffer.end_sample();
        let since = |at: u64| samples_to_ms(now.saturating_sub(at) as usize);
        let audio_ms = since(start);
        if !self.worker.is_idle() {
            return;
        }
        let pace = self.worker.pace(self.link.near, audio_ms);
        if !pace.due(audio_ms, since(self.last_partial_at)) {
            return;
        }
        // 말이 멈췄으면 곧 구간이 닫혀 확정된 글이 나온다.
        let long = self.is_long(now);
        let rests = long && !(self.segmenter.talking() && pace.due_when_long(audio_ms, since(self.any_partial_at)));
        let Wishes { options, partials } = (self.wishes)();
        // 언어가 자동이면 중간 결과에서 고른 언어를 확정할 때 쓰기도 하므로 줄이지 않는다.
        if !partials || rests && options.language.is_some() {
            return;
        }
        let pcm = self.hear(start, now);
        if self.worker.offer_partial(self.id, self.link, pcm, options) {
            (self.last_partial_at, self.any_partial_at) = (now, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use verbatim_core::{
        audio::{CHUNK_SAMPLES, SAMPLE_RATE},
        sample::Sample,
        settings::Settings,
    };

    use super::*;
    use crate::{
        asr::{Abort, Transcript},
        samples,
        worker::AsrEvent,
    };

    fn wishes() -> Wishes {
        Wishes { options: AsrOptions { language: Some("ko".to_owned()), ..AsrOptions::default() }, partials: true }
    }

    const LEAD_MS: u64 = Vad::LEAD * 1_000 / SAMPLE_RATE as u64;

    /// 구간마다 음성 모델이 들은 소리의 길이, 그 가운데 앞에 붙인 것, 구간의 길이(ms)를 적는다.
    ///
    /// `moved`번째 조각부터는 다른 입력란에 말한다.
    fn heard(pcm: &[f32], moved: usize, whispers: bool) -> Vec<(u64, u64, u64)> {
        let (asked, told) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
        let (asks, tells) = (asked.clone(), told.clone());
        let transcribe = move |pcm: &[f32], options: &AsrOptions| {
            asks.lock().unwrap().push((samples_to_ms(pcm.len()), samples_to_ms(options.lead)));
            Transcript::fake("ko", samples_to_ms(pcm.len() - options.lead), 1, false)
        };
        let worker = AsrWorker::new(transcribe, Abort::default(), move |event| {
            if let AsrEvent::Final { pcm, .. } = event {
                tells.lock().unwrap().push(samples_to_ms(pcm.len()));
            }
        });
        let mut vad = Vad::new();
        let wishes = || Wishes { partials: false, ..wishes() };
        let config = VadConfig { whispers, ..Settings::default().vad_config() };
        let mut session = DictationSession::new(&mut vad, &config, &worker, &wishes, 0, |_| {});
        for (i, chunk) in pcm.chunks(CHUNK_SAMPLES).enumerate() {
            if i == moved {
                session.skip_to(7);
            }
            session.feed(chunk).unwrap();
        }
        session.finish();
        while !worker.is_idle() {
            std::thread::yield_now();
        }
        drop(worker);
        let (asked, told) = (asked.lock().unwrap(), told.lock().unwrap());
        asked.iter().zip(&*told).map(|(&(all, lead), &own)| (all, lead, own)).collect()
    }

    /// 모델의 확률만으로 나눈 구간을 [`heard`]와 같은 모양으로 적는다.
    fn model_alone(pcm: &[f32]) -> Vec<(u64, u64, u64)> {
        let mut model = verbatim_nn::audio::Vad::new();
        let config = Settings::default().vad_config();
        let (mut segmenter, mut events) = (VadSegmenter::new(&config), Vec::new());
        for chunk in pcm.chunks(config.frame_samples) {
            model.feed(chunk, |prob| events.extend(segmenter.accept(prob))).unwrap();
        }
        events.extend(segmenter.flush(pcm.len() as u64));
        let own = |event| match event {
            VadEvent::End { start, end, .. } => Some(samples_to_ms((end - start) as usize)),
            _ => None,
        };
        events.into_iter().filter_map(own).map(|own| (own, 0, own)).collect()
    }

    #[test]
    fn the_sound_before_a_whisper_is_heard_but_is_not_part_of_it() {
        let mut seed = 1_u32;
        let mut noise = |ms, loud: f32| -> Vec<f32> {
            let next = |_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                loud * ((seed >> 8) as f32 / (1 << 23) as f32 - 1.0)
            };
            (0..ms_to_samples(ms)).map(next).collect()
        };
        // 조용한 방에서 두 번 속삭인다.
        let pcm =
            [noise(10_000, 0.002), noise(2_000, 0.01), noise(2_000, 0.002), noise(2_000, 0.01), noise(1_000, 0.002)];
        for moved in [usize::MAX, 13 * SAMPLE_RATE / CHUNK_SAMPLES] {
            let heard = heard(&pcm.concat(), moved, true);
            assert_eq!(heard.len(), 2, "{heard:?}");
            assert!(heard.iter().all(|(all, lead, own)| all - lead == *own), "{heard:?}");
            // 오래 말이 없었으면 정해 둔 만큼만, 앞 구간이 있으면 그 끝에서부터 듣는다.
            assert_eq!(heard[0].1, LEAD_MS);
            assert!((1_000..2_000).contains(&heard[1].1), "{heard:?}");
        }
        // 드문드문 찾아진 짧은 속삭임은 모아 듣고, 겹친 소리를 두 번 듣지 않는다.
        for pause in [300, 650, 700] {
            let burst = [noise(200, 0.02), noise(pause, 0.002)].concat();
            let heard = heard(&[noise(9_000, 0.002), burst.repeat(6), noise(2_000, 0.002)].concat(), usize::MAX, true);
            assert!(!heard.is_empty() && heard[0].1 > 1_000, "{pause} {heard:?}");
            let all: u64 = heard.iter().map(|(all, ..)| all).sum();
            assert!(all < LEAD_MS + 6 * (200 + u64::from(pause)), "{pause} {heard:?}");
        }
        // 속삭임을 찾지 않으면 모델이 찾은 구간뿐이다.
        assert_eq!(heard(&pcm.concat(), usize::MAX, false), []);
        assert_eq!(model_alone(&pcm.concat()), []);
        // 숨소리 하나는 넘기지 않는다.
        assert_eq!(heard(&[noise(9_000, 0.002), noise(500, 0.02), noise(2_000, 0.002)].concat(), usize::MAX, true), []);
        // 보통 목소리는 그 구간만 듣는다. 말하기 전에 쉰 숨은 상관없다.
        for (sample, breath) in
            [Sample::Ko10, Sample::Ko26, Sample::En26].into_iter().flat_map(|s| [(s, 0.0), (s, 0.05)])
        {
            let before = [noise(5_000, 0.002), noise(500, breath), noise(700, 0.002)].concat();
            let pcm = [before, samples::pcm(sample)].concat();
            assert_eq!(heard(&pcm, usize::MAX, false), model_alone(&pcm));
            let heard = heard(&pcm, usize::MAX, true);
            assert!(!heard.is_empty() && heard.iter().all(|(_, lead, _)| *lead == 0), "{breath} {heard:?}");
        }
    }

    /// 전사한 음성의 길이를 글로 적는 가짜 엔진으로 샘플 하나를 처리하고, 생긴 일을 순서대로 적는다.
    fn run(sample: Sample, first_id: i32) -> (Vec<String>, i32) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let results = log.clone();
        let transcribe = |pcm: &[f32], options: &AsrOptions| {
            let language = options.language.as_deref().unwrap_or("auto");
            Transcript::fake(language, samples_to_ms(pcm.len() - options.lead), 1, false)
        };
        let worker = AsrWorker::new(transcribe, Abort::default(), move |event| {
            if let AsrEvent::Final { id, result, .. } = event {
                results.lock().unwrap().push(format!("final {id} {} {}", result.text, result.audio_ms));
            }
        });
        let mut vad = Vad::new();
        let (config, mut levels) = (Settings::default().vad_config(), 0);
        let mut session = DictationSession::new(&mut vad, &config, &worker, &wishes, first_id, |event| match event {
            SessionEvent::Audio(level) => {
                assert!((level::FLOOR_DB..=0.0).contains(&level.db));
                levels += 1;
            }
            SessionEvent::Started { id, .. } => log.lock().unwrap().push(format!("start {id}")),
            SessionEvent::Closed { id, audio_ms, language } => {
                log.lock().unwrap().push(format!("close {id} {} {audio_ms}", language.unwrap_or_default()));
            }
            SessionEvent::Discarded(id) => log.lock().unwrap().push(format!("discard {id}")),
        });
        let pcm = samples::pcm(sample);
        for chunk in pcm.chunks(CHUNK_SAMPLES) {
            session.feed(chunk).unwrap();
        }
        let next_id = session.finish();
        assert_eq!(levels, pcm.len().div_ceil(CHUNK_SAMPLES));
        while !worker.is_idle() {
            std::thread::yield_now();
        }
        drop(worker);
        let log = log.lock().unwrap().clone();
        (log, next_id)
    }

    #[test]
    fn speech_is_split_into_numbered_segments() {
        let (log, next_id) = run(Sample::Ko10, 7);
        let of = |kind: &str| log.iter().filter(|l| l.starts_with(kind)).cloned().collect::<Vec<_>>();
        assert_eq!(of("start"), ["start 7"]);
        assert_eq!(next_id, 8);
        // 닫힌 구간의 언어와 길이가 전사한 것과 같다.
        let closed = of("close");
        assert_eq!(closed.len(), 1);
        assert_eq!(of("final"), [closed[0].replace("close", "final")]);
    }

    /// 언어를 `language`로 두고 샘플을 네 번 받아쓰며, 세 번째부터 오래 이어진 것으로 본다. 구간마다 뽑은 중간 결과의 수와 확정한 음성을 돌려준다.
    fn run_long(language: Option<&str>) -> ([usize; 4], Vec<(i32, u64)>) {
        let wishes = || {
            let options = AsrOptions { language: language.map(str::to_owned), ..AsrOptions::default() };
            Wishes { options, partials: true }
        };
        let log = Arc::new(Mutex::new((Vec::new(), Vec::new())));
        let results = log.clone();
        let transcribe = |pcm: &[f32], _: &AsrOptions| Transcript::fake("ko", samples_to_ms(pcm.len()), 100, false);
        let worker = AsrWorker::new(transcribe, Abort::default(), move |event| match event {
            AsrEvent::Partial { id, .. } => results.lock().unwrap().0.push(id),
            AsrEvent::Final { id, result, .. } => results.lock().unwrap().1.push((id, result.audio_ms)),
            _ => {}
        });
        let (mut vad, config) = (Vad::new(), Settings::default().vad_config());
        let mut session = DictationSession::new(&mut vad, &config, &worker, &wishes, 0, |_| {});
        // 5초쯤 말하고 5초쯤 쉬는 샘플이다.
        let pcm = samples::pcm(Sample::Ko10);
        session.ease(samples_to_ms(2 * pcm.len()));
        for chunk in (0..4).flat_map(|_| pcm.chunks(CHUNK_SAMPLES)) {
            session.feed(chunk).unwrap();
            while !worker.is_idle() {
                std::thread::yield_now();
            }
        }
        session.finish();
        while !worker.is_idle() {
            std::thread::yield_now();
        }
        drop(worker);
        let (partials, finals) = &*log.lock().unwrap();
        ([0, 1, 2, 3].map(|id| partials.iter().filter(|&&own| own == id).count()), finals.clone())
    }

    #[test]
    fn a_long_dictation_shows_its_words_less_often_and_writes_the_same() {
        let (rare, finals) = run_long(Some("ko"));
        assert!(rare[0] > 4 && rare[1] > 4 && rare[2..] == [1, 1], "{rare:?}");
        // 언어가 자동이면 줄이지 않는다. 확정하는 음성은 같다.
        let (often, same) = run_long(None);
        assert!(often.iter().all(|&count| count > 4), "{often:?}");
        assert_eq!(finals, same);
        assert_eq!(finals.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [0, 1, 2, 3]);
    }

    #[test]
    fn numbers_can_be_skipped_between_and_inside_segments() {
        let worker = AsrWorker::new(|_, _| Transcript::fake("", 0, 0, false), Abort::default(), |_| {});
        let (mut vad, config) = (Vad::new(), Settings::default().vad_config());
        let mut log = Vec::new();
        let mut session = DictationSession::new(&mut vad, &config, &worker, &wishes, 3, |event| match event {
            SessionEvent::Started { id, .. } => log.push(("start", id)),
            SessionEvent::Closed { id, .. } => log.push(("close", id)),
            SessionEvent::Audio(_) | SessionEvent::Discarded(_) => {}
        });
        // 말은 1.75초부터 6.5초까지다. 첫 번째는 말하는 도중에, 두 번째는 말과 말 사이에 건너뛴다.
        let pcm = samples::pcm(Sample::Ko10);
        for (round, skip) in [(0, 3 * SAMPLE_RATE), (1, 0), (2, usize::MAX)] {
            for (i, chunk) in pcm.chunks(CHUNK_SAMPLES).enumerate() {
                if i == skip / CHUNK_SAMPLES {
                    session.skip_to((round + 1) * 100);
                }
                session.feed(chunk).unwrap();
            }
        }
        assert_eq!(session.finish(), 202);
        let expected = [("start", 3), ("close", 3), ("start", 200), ("close", 200), ("start", 201), ("close", 201)];
        assert_eq!(log, expected);
    }

    #[test]
    fn silence_opens_no_segment() {
        let mut vad = Vad::new();
        let transcribe = |_: &[f32], _: &AsrOptions| Transcript::fake("", 0, 0, false);
        let worker = AsrWorker::new(transcribe, Abort::default(), |_| {});
        let config = Settings::default().vad_config();
        let mut session = DictationSession::new(&mut vad, &config, &worker, &wishes, 3, |event| {
            assert!(matches!(event, SessionEvent::Audio(_)), "{event:?}");
        });
        for _ in 0..100 {
            session.feed(&[0.0; CHUNK_SAMPLES]).unwrap();
        }
        assert_eq!(session.finish(), 3);
    }

    /// 말이 시작되고 버려진 것을 worker에 알려야, 다시 받아쓰는 동안 이어서 한 말이 늦지 않고 잡음 때문에 다시 받아쓰기를 거르지 않는다.
    #[test]
    fn the_worker_is_told_when_speech_starts_and_is_dropped() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (told, abort) = (log.clone(), Abort::default());
        let (stop, (hear, heard)) = (abort.clone(), std::sync::mpsc::channel::<()>());
        let transcribe = move |pcm: &[f32], _: &AsrOptions| {
            // 시험이 실패해 보내는 쪽이 없어져도 끝난다.
            let _ = heard.recv();
            Transcript::fake("first", samples_to_ms(pcm.len()), 1, false)
        };
        // 그만두게 할 때까지 다시 받아쓴다.
        let rewrite = move |said: Transcript, _: &[f32], _: &AsrOptions, begin: &dyn Fn(&Transcript) -> bool| {
            let begun = begin(&said);
            while begun && !stop.is_set() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            said
        };
        let worker = AsrWorker::rewriting(transcribe, rewrite, abort, move |event| match event {
            AsrEvent::First { id, .. } => told.lock().unwrap().push(format!("first {id}")),
            AsrEvent::Final { id, .. } => told.lock().unwrap().push(format!("final {id}")),
            _ => {}
        });
        let hear = hear;
        let wishes = || Wishes { partials: false, ..wishes() };
        let (mut vad, config) = (Vad::new(), Settings::default().vad_config());
        let mut session = DictationSession::new(&mut vad, &config, &worker, &wishes, 0, |event| match event {
            SessionEvent::Started { id, .. } => log.lock().unwrap().push(format!("start {id}")),
            SessionEvent::Closed { id, .. } => log.lock().unwrap().push(format!("close {id}")),
            SessionEvent::Discarded(id) => log.lock().unwrap().push(format!("discard {id}")),
            SessionEvent::Audio(_) => {}
        });
        let mut feed = |pcm: &[f32]| pcm.chunks(CHUNK_SAMPLES).for_each(|chunk| session.feed(chunk).unwrap());
        let pcm = samples::pcm(Sample::Ko10);
        // 말은 1.75초부터 6.5초까지다. 0.2초만 남기면 말로 보지 않는다.
        let quiet = vec![0.0; SAMPLE_RATE];
        let blip = [&quiet, &pcm[40_000..43_200], &quiet[..]].concat();
        feed(&pcm);
        feed(&blip);
        assert_eq!(*log.lock().unwrap(), ["start 0", "close 0", "start 1", "discard 1"]);
        // 버린 뒤에 처음 글이 나왔으므로 다시 받아쓴다.
        hear.send(()).unwrap();
        let asked = std::time::Instant::now();
        while !log.lock().unwrap().iter().any(|line| line == "first 0") {
            assert!(asked.elapsed().as_secs() < 60, "it is not written again");
            std::thread::yield_now();
        }
        feed(&pcm[..3 * SAMPLE_RATE]);
        let lines = log.lock().unwrap().split_off(4);
        assert_eq!(lines, ["first 0", "final 0", "start 2"]);
        hear.send(()).unwrap();
        session.finish();
    }
}
