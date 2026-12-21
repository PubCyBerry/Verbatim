//! 녹음 한 번(시작부터 정지까지)의 스트리밍 처리.

use verbatim_core::{
    audio::{AudioBuffer, AudioChunk, AutoGain, level, samples_to_ms},
    ipc::Meter,
    partial::{INTERVAL_MS, MIN_AUDIO_MS},
    settings::Settings,
    vad::{VadConfig, VadEvent, VadSegmenter, ms_to_samples},
};

use crate::{Result, asr::AsrOptions, vad::Vad, worker::AsrWorker};

/// 녹음을 처리하면서 생기는 일. 구간 번호는 앱 전체에서 겹치지 않는다.
#[derive(Debug)]
pub enum SessionEvent {
    /// 입력 조각 하나를 처리했다.
    Audio(Meter),
    /// 말소리가 시작됐다.
    Started(i32),
    /// VAD가 구간을 닫아 전사 대기열에 넣었다.
    Closed { id: i32, audio_ms: u64 },
    /// 너무 짧은 소리라 버렸다.
    Discarded(i32),
}

/// 오디오 조각을 받을 때마다 VAD로 음성 확률을 구하고, [`VadSegmenter`]가 구간을 닫으면 그 구간을 [`AsrWorker`]에
/// final로 넘긴다. 구간이 열려 있는 동안에는 구간의 시작부터 지금까지의 오디오를 partial로 넘긴다.
pub struct DictationSession<'a, E> {
    vad: &'a mut Vad,
    worker: &'a AsrWorker,
    /// 전사를 요청할 때마다 읽는다. 녹음 도중에 바꾼 설정은 다음 요청부터 적용된다.
    settings: &'a dyn Fn() -> Settings,
    on_event: E,
    buffer: AudioBuffer,
    segmenter: VadSegmenter,
    gain: Option<AutoGain>,
    /// 다음에 여는 구간의 번호에서 [`VadSegmenter`]가 매긴 번호를 뺀 값.
    first_id: i32,
    next_id: i32,
    /// 침묵하는 동안 남겨 두는 샘플 수. 말이 시작되면 그 앞부분까지 구간에 넣는다.
    idle_keep: u64,
    last_partial_at: u64,
    last_prob: f32,
}

impl<'a, E: FnMut(SessionEvent)> DictationSession<'a, E> {
    /// `first_id`는 이 녹음의 첫 구간에 붙일 번호다. 음성 판정 설정과 자동 증폭은 지금 설정으로 고정된다.
    pub fn new(
        vad: &'a mut Vad,
        worker: &'a AsrWorker,
        settings: &'a dyn Fn() -> Settings,
        first_id: i32,
        on_event: E,
    ) -> Self {
        vad.reset();
        let now = settings();
        let config = VadConfig { frame_samples: vad.frame_samples(), ..now.vad_config() };
        Self {
            idle_keep: ms_to_samples(config.pre_roll_ms) + 2 * config.frame_samples as u64,
            segmenter: VadSegmenter::new(&config),
            gain: now.auto_gain.then(AutoGain::default),
            buffer: AudioBuffer::default(),
            vad,
            worker,
            settings,
            on_event,
            first_id,
            next_id: first_id,
            last_partial_at: 0,
            last_prob: 0.0,
        }
    }

    pub fn feed(&mut self, chunk: AudioChunk) -> Result<()> {
        let input_db = level::to_db(level::peak(&chunk.samples));
        // VAD와 전사 모델에는 같은 (증폭한) 오디오가 들어간다.
        let audio = match &mut self.gain {
            Some(gain) => gain.process(&chunk.samples),
            None => chunk.samples,
        };
        self.buffer.append(&audio);
        for prob in self.vad.feed(&audio)? {
            self.last_prob = prob;
            for event in self.segmenter.accept(prob) {
                self.on_vad(event);
            }
        }
        (self.on_event)(SessionEvent::Audio(Meter {
            prob: self.last_prob,
            in_speech: self.segmenter.in_speech(),
            input_db,
            gain_db: self.gain.as_ref().map_or(0.0, |g| level::to_db(g.gain())),
            channel_db: chunk.channel_peaks.map(|peaks| peaks.map(level::to_db)),
        }));
        match self.segmenter.current() {
            Some((id, start)) => self.offer_partial(id, start),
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
        self.next_id
    }

    fn on_vad(&mut self, event: VadEvent) {
        match event {
            VadEvent::Start { id, start } => {
                self.next_id = self.first_id + id + 1;
                self.last_partial_at = start;
                (self.on_event)(SessionEvent::Started(self.first_id + id));
            }
            VadEvent::End { id, start, end, .. } => {
                let id = self.first_id + id;
                let pcm = self.buffer.copy_range(start, end);
                self.buffer.drop_before(end);
                let settings = (self.settings)();
                (self.on_event)(SessionEvent::Closed { id, audio_ms: samples_to_ms(pcm.len()) });
                self.worker.submit_final(id, pcm, options(settings));
            }
            VadEvent::Discard { id } => (self.on_event)(SessionEvent::Discarded(self.first_id + id)),
        }
    }

    fn offer_partial(&mut self, id: i32, start: u64) {
        let now = self.buffer.end_sample();
        let audio = now.saturating_sub(start);
        let since_last = now.saturating_sub(self.last_partial_at);
        if audio < ms_to_samples(MIN_AUDIO_MS) || since_last < ms_to_samples(INTERVAL_MS) {
            return;
        }
        let settings = (self.settings)();
        if !settings.partials || !self.worker.is_idle() || !self.worker.partial_fits(samples_to_ms(audio as usize)) {
            return;
        }
        if self.worker.offer_partial(self.first_id + id, self.buffer.copy_range(start, now), options(settings)) {
            self.last_partial_at = now;
        }
    }
}

fn options(settings: Settings) -> AsrOptions {
    AsrOptions { language: settings.language, clean: settings.clean, words: settings.word_timestamps }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use verbatim_core::{audio::CHUNK_SAMPLES, sample::Sample};

    use super::*;
    use crate::{
        asr::{Abort, Transcript},
        samples, testing,
        worker::AsrEvent,
    };

    /// 전사한 음성의 길이를 글로 적는 가짜 엔진으로 샘플 하나를 처리하고, 생긴 일을 순서대로 적는다.
    fn run(sample: Sample, settings: Settings, first_id: i32) -> (Vec<String>, i32) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let results = log.clone();
        let transcribe = |pcm: &[f32], options: &AsrOptions| {
            let language = options.language.as_deref().unwrap_or("auto");
            Transcript::fake(language, samples_to_ms(pcm.len()), 1, false)
        };
        let worker = AsrWorker::new(transcribe, Abort::default(), false, move |event| {
            if let AsrEvent::Final { id, result, .. } = event {
                results.lock().unwrap().push(format!("final {id} {} {}", result.text, result.audio_ms));
            }
        });
        let mut vad = Vad::open(&testing::vad_model()).unwrap();
        let read = move || settings.clone();
        let mut meters = 0;
        let mut session = DictationSession::new(&mut vad, &worker, &read, first_id, |event| match event {
            SessionEvent::Audio(meter) => {
                assert!((0.0..=1.0).contains(&meter.prob));
                meters += 1;
            }
            SessionEvent::Started(id) => log.lock().unwrap().push(format!("start {id}")),
            SessionEvent::Closed { id, audio_ms } => log.lock().unwrap().push(format!("close {id} {audio_ms}")),
            SessionEvent::Discarded(id) => log.lock().unwrap().push(format!("discard {id}")),
        });
        let pcm = samples::pcm(sample);
        for chunk in pcm.chunks(CHUNK_SAMPLES) {
            session.feed(AudioChunk { samples: chunk.to_vec(), channel_peaks: None }).unwrap();
        }
        let next_id = session.finish();
        assert_eq!(meters, pcm.len().div_ceil(CHUNK_SAMPLES));
        while !worker.is_idle() {
            std::thread::yield_now();
        }
        drop(worker);
        let log = log.lock().unwrap().clone();
        (log, next_id)
    }

    #[test]
    fn speech_is_split_into_numbered_segments() {
        let settings = Settings { language: Some("ko".to_owned()), ..Settings::default() };
        let (log, next_id) = run(Sample::Ko10, settings, 7);
        let of = |kind: &str| log.iter().filter(|l| l.starts_with(kind)).cloned().collect::<Vec<_>>();
        assert_eq!(of("start"), ["start 7"]);
        assert_eq!(next_id, 8);
        // 닫힌 구간의 길이와 전사한 음성의 길이가 같다.
        let closed = of("close");
        assert_eq!(closed.len(), 1);
        assert_eq!(of("final"), [closed[0].replace("close 7", "final 7 ko")]);
    }

    #[test]
    fn silence_opens_no_segment() {
        let mut vad = Vad::open(&testing::vad_model()).unwrap();
        let transcribe = |_: &[f32], _: &AsrOptions| Transcript::fake("", 0, 0, false);
        let worker = AsrWorker::new(transcribe, Abort::default(), false, |_| {});
        let settings = Settings::default;
        let mut session = DictationSession::new(&mut vad, &worker, &settings, 3, |event| {
            assert!(matches!(event, SessionEvent::Audio(_)), "{event:?}");
        });
        for _ in 0..100 {
            session.feed(AudioChunk { samples: vec![0.0; CHUNK_SAMPLES], channel_peaks: None }).unwrap();
        }
        assert_eq!(session.finish(), 3);
    }
}
