//! 저장한 녹음으로 다시 받아쓰기.
//!
//! 음성 파일을 받아쓰는 것과 같은 길을 쓰고, 고른 파일 대신 기록의 녹음을 읽는다. 새 기록을 만들어 앞의 기록은 바꾸지 않는다. 녹음은 복사하지
//! 않고 두 기록이 함께 쓴다.

use std::{
    fs::File,
    io::{self, Read as _, Seek, SeekFrom},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use verbatim_core::{
    audio::{SAMPLE_RATE, WAV_HEADER, decode_pcm, samples_to_ms},
    catalog::Model,
    import::Step,
    say,
};
use verbatim_engine::{
    asr::{Asr, Placement},
    error, info,
};

use super::{Controller, engine::millis, turn::Turn, writer::SPARE_MEMORY};
use crate::{
    platform,
    sound::{Ended, SoundSource, Step as Read},
};

/// 처음부터 끝까지 읽는 녹음 파일.
pub(super) struct Recorded {
    file: File,
    /// 아직 읽지 않은 샘플의 수.
    left: u64,
    length_ms: u64,
    ended: Option<Ended>,
}

impl Recorded {
    pub(super) fn open(path: &Path, samples: u64) -> io::Result<Self> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(WAV_HEADER as u64))?;
        Ok(Self { file, left: samples, length_ms: samples_to_ms(samples as usize), ended: None })
    }
}

impl Recorded {
    /// `from`부터 `count`개의 샘플. 차례대로 읽는 것과 섞어 쓰지 않는다.
    pub(super) fn part(&mut self, from: u64, count: usize) -> io::Result<Vec<f32>> {
        self.file.seek(SeekFrom::Start(WAV_HEADER as u64 + 2 * from))?;
        let mut bytes = vec![0; 2 * count];
        self.file.read_exact(&mut bytes)?;
        let mut sound = Vec::new();
        decode_pcm(&bytes, &mut sound);
        Ok(sound)
    }
}

impl SoundSource for Recorded {
    fn length_ms(&self) -> Option<u64> {
        Some(self.length_ms)
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Read {
        if let Some(why) = self.ended {
            return Read::Done(why);
        }
        let count = self.left.min(SAMPLE_RATE as u64);
        let mut bytes = vec![0; 2 * count as usize];
        if let Err(e) = self.file.read_exact(&mut bytes) {
            error!("Verbatim", "could not read the recording: {e}");
            self.ended = Some(Ended::Cut);
            return Read::Done(Ended::Cut);
        }
        decode_pcm(&bytes, out);
        self.left -= count;
        if self.left > 0 {
            return Read::More;
        }
        self.ended = Some(Ended::Whole);
        Read::Done(Ended::Whole)
    }
}

/// 다른 앱이 쓸 수 있는 메모리가 이보다 적으면 모델을 하나 더 열지 않는다. 가중치는 파일에서 읽은 것이라 시스템이 비울 수 있지만, 비우면 다시
/// 읽느라 느려진다.
const ROOM_TO_OPEN: u64 = 1 << 30;

/// 녹음을 다시 받아쓰는 동안만 열어 두는 음성 모델.
///
/// 지금 쓰는 모델은 닫지 않는다. 그래서 도중에 말해도 바로 받아쓰고, 끝난 뒤에 되돌릴 것이 없다.
#[derive(Default)]
pub(super) struct Chosen {
    /// 열려 있거나 여는 중인지 여부.
    held: AtomicBool,
    asr: Mutex<Option<Arc<Mutex<Asr>>>>,
}

impl Chosen {
    pub(super) fn is_broken(&self) -> bool {
        self.asr.is_poisoned()
    }
}

impl Controller {
    /// 기록 `from`의 녹음을 음성 모델 `model`로 처음부터 다시 받아써 새 기록을 만든다. 시작했으면 새 기록의 번호를 돌려준다.
    pub(super) fn transcribe_again(&'static self, from: u64, model: Model) -> Option<u64> {
        let Some(turn) = self.take_turn() else {
            self.view.notice(say::app::file_busy());
            return None;
        };
        let started = self.start_again(turn, from, model, false);
        match &started {
            Ok(record) => info!("Verbatim", "transcribing a recording again as {record} with {}", model.id),
            Err((_, why)) => self.view.notice(*why),
        }
        started.ok()
    }

    /// 앱이 끝나거나 모델을 열지 못해 받아쓰지 못한 녹음이 있으면 하나를 받아써 그 기록을 채운다. 끝나면 다음 것을 한다.
    ///
    /// 앱이 끝난 까닭이 그 녹음일 수 있으므로 한 기록에 한 번만 한다. 그 뒤에는 사용자가 누를 때 한다. 받아쓰는 화면에 보이는 기록은 거기에서 누를
    /// 수 있으므로 하지 않는다.
    pub(super) fn fill_sounds(&'static self) {
        let model = self.view.read(|s| s.ready().is_some().then_some(s.settings.model));
        let Some(model) = model.filter(|_| self.autotests.is_idle()) else { return };
        let waiting = {
            let sessions = self.open_records();
            let records = self.records.lock().unwrap();
            Some(&records)
                .filter(|records| !records.is_reading())
                .and_then(|r| r.waiting_sound(|id| sessions.contains(&id)))
        };
        // 다른 일을 하고 있거나 사용자가 고른 파일이 열리는 중이면, 그것이 끝날 때 다시 부른다.
        let turn = || {
            let opening = self.importer.opening.lock().unwrap();
            opening.tickets.is_empty().then(|| self.take_turn()).flatten()
        };
        let Some((id, turn)) = waiting.and_then(|id| Some((id, turn()?))) else { return };
        match self.start_again(turn, id, model, true) {
            Ok(record) => info!("Verbatim", "transcribing the sound left without words in {record}"),
            Err((turn, why)) => {
                error!("Verbatim", "could not fill a record: {why}");
                turn.give_up();
            }
        }
    }

    /// 시작하지 못했으면 차례를 까닭과 함께 돌려준다.
    fn start_again(
        &'static self,
        turn: Turn,
        from: u64,
        model: Model,
        by_itself: bool,
    ) -> Result<u64, (Turn, &'static str)> {
        if !self.files.installed(model) {
            return Err((turn, say::app::chosen_missing()));
        }
        let record = match self.share_again(from) {
            Ok(record) => record,
            Err(why) => return Err((turn, why)),
        };
        let source = {
            let records = self.records.lock().unwrap();
            let path = records.tape(record).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound));
            path.and_then(|path| Recorded::open(&path, records.tape_samples(record)))
        };
        match source {
            Ok(source) => {
                self.transcribe_sound(turn, record, String::new(), Some((model, by_itself)), Box::new(source));
                Ok(record)
            }
            Err(e) => {
                error!("Verbatim", "could not open the recording: {e}");
                self.end_import(record, |_| {}, None);
                Err((turn, say::app::unread_tape()))
            }
        }
    }

    /// 다시 받아쓰려고 연 모델.
    pub(super) fn chosen_asr(&self) -> Option<Arc<Mutex<Asr>>> {
        self.importer.chosen.asr.lock().unwrap().clone()
    }

    /// 다시 받아쓸 모델을 더 열어야 하는지 여부. 지금 쓰는 모델이면 그것을 쓴다. 다시 받아쓰는 사이에 설정에서 모델을 바꿀 수 있으므로 구간마다
    /// 본다.
    pub(super) fn needs_chosen(&self, model: Model) -> bool {
        let used = self.engine.read().unwrap().as_ref().is_some_and(|engine| engine.model == model);
        !used && self.chosen_asr().is_none()
    }

    /// 다시 받아쓰려고 연 모델이 있는데 메모리가 모자란지 여부.
    pub(super) fn is_chosen_short(&self) -> bool {
        self.chosen_asr().is_some() && platform::available_memory() < SPARE_MEMORY
    }

    /// 다시 받아쓸 모델을 연다. 열지 못하면 까닭을 돌려준다.
    pub(super) fn open_chosen(&'static self, model: Model) -> Result<(), &'static str> {
        self.show_import(Step::Opening);
        self.importer.chosen.held.store(true, Ordering::SeqCst);
        if !self.files.installed(model) {
            return Err(say::app::chosen_missing());
        }
        let started = Instant::now();
        let saved = self.is_stored(model);
        let available = platform::available_memory();
        if available < if saved { 0 } else { model.size_bytes } + ROOM_TO_OPEN {
            info!("Verbatim", "no memory to transcribe again: model={} available={}MB", model.id, available >> 20);
            return Err(say::app::chosen_too_big());
        }
        let threads = self.view.settings().threads;
        let opened = self.preload(model, false).and_then(|()| self.open_asr(model, threads, Placement::Cpu));
        let asr = opened.map_err(|e| {
            error!("Verbatim", "could not open the chosen model: model={} {e}", model.id);
            say::app::chosen_failed()
        })?;
        let asr = Arc::new(Mutex::new(asr));
        *self.importer.chosen.asr.lock().unwrap() = Some(asr.clone());
        info!(
            "Verbatim",
            "chosen model ready: model={} threads={threads} load={}ms saved={saved} rss={}MB",
            model.id,
            millis(started),
            platform::rss_bytes() >> 20
        );
        self.save_chosen(&asr);
        Ok(())
    }

    /// 다시 놓은 가중치를 파일로 저장하고 그 파일을 쓰게 한다. [`save_weights`](Self::save_weights)와 같은 까닭이다.
    fn save_chosen(&'static self, asr: &Arc<Mutex<Asr>>) {
        let Some(unsaved) = asr.lock().unwrap().unsaved() else { return };
        let asr = Arc::downgrade(asr);
        self.save(unsaved, move || {
            // 저장하는 사이에 닫았을 수 있다.
            let Some(asr) = asr.upgrade() else { return };
            if let Err(e) = asr.lock().unwrap().reopen() {
                error!("Verbatim", "could not use the saved weights of the chosen model: {e}");
            }
        });
    }

    #[cfg(test)]
    pub fn chosen_is_closed(&self) -> bool {
        !self.importer.chosen.held.load(Ordering::SeqCst) && self.chosen_asr().is_none()
    }

    /// 다시 받아쓰려고 연 모델을 닫는다.
    pub(super) fn close_chosen(&self) {
        let asr = self.importer.chosen.asr.lock().unwrap().take();
        drop(asr);
        self.importer.chosen.held.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;
    use verbatim_core::audio::{encode_pcm, wav_header};

    use super::*;

    #[test]
    fn a_recording_is_read_to_the_end() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("1.wav");
        let pcm: Vec<f32> = (0..2 * SAMPLE_RATE + 100).map(|i| (i % 1000) as f32 / 32768.0).collect();
        let mut bytes = wav_header(pcm.len() as u64).to_vec();
        encode_pcm(&pcm, &mut bytes);
        fs::write(&path, &bytes).unwrap();
        let read = |samples: usize| {
            let mut source = Recorded::open(&path, samples as u64).unwrap();
            let (mut out, mut steps) = (Vec::new(), 0);
            let ended = loop {
                steps += 1;
                if let Read::Done(why) = source.read(&mut out) {
                    break why;
                }
            };
            assert_eq!(source.read(&mut out), Read::Done(ended), "the answer stays");
            (out, steps, ended)
        };
        assert_eq!(read(pcm.len()), (pcm.clone(), 3, Ended::Whole));
        assert_eq!(Recorded::open(&path, pcm.len() as u64).unwrap().length_ms(), Some(2006));
        // 읽는 도중에 파일이 짧아졌다.
        let (out, _, ended) = read(3 * SAMPLE_RATE);
        assert_eq!((out.len(), ended), (2 * SAMPLE_RATE, Ended::Cut));
        assert_eq!(read(0), (Vec::new(), 1, Ended::Whole));
    }
}
