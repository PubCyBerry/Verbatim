//! 녹음 파일에 적기. 16 kHz mono PCM 16-bit WAV이다.
//!
//! 뒤에 이어 적기만 하고, 머리에 적는 길이는 적기를 마칠 때 고친다. 도중에 앱이 끝나면 머리의 길이가 틀린 채로 남으므로, 파일을 읽기 전에
//! [`mend`]로 고친다.

use std::{
    fmt,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    time::{Duration, Instant},
};

use verbatim_core::audio::{WAV_HEADER, WAV_MOST, encode_pcm, samples_to_ms, wav_header};

/// 남은 공간이 이보다 적으면 녹음 파일을 적지 않는다. 글을 저장할 자리는 남긴다.
const SPARE: u64 = 500 << 20;

/// 남은 공간을 보는 간격(바이트).
const CHECK: u64 = 1 << 20;

/// 녹음 파일에 더 적지 못하는 까닭.
#[derive(Debug)]
pub enum Halt {
    /// 저장 공간이 모자라거나 파일이 WAV의 한도에 닿았다.
    Full,
    Failed(io::Error),
}

impl fmt::Display for Halt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full => write!(f, "no space left for the recording"),
            Self::Failed(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for Halt {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::StorageFull { Self::Full } else { Self::Failed(error) }
    }
}

/// 적고 있는 녹음 파일.
pub struct Tape {
    file: File,
    /// 파일에 든 샘플의 수. 다음 조각이 들어갈 자리다.
    samples: u64,
    /// 남은 공간(바이트).
    free: Box<dyn Fn() -> u64 + Send>,
    /// 남은 공간을 마지막으로 본 뒤에 적은 바이트.
    unchecked: u64,
    bytes: Vec<u8>,
    /// 가장 오래 걸린 쓰기.
    pub slowest: Duration,
}

impl Tape {
    /// 없으면 만들고, 있으면 그 뒤에 이어 적는다. 있는 파일에 든 것은 그대로다.
    pub fn open(path: &Path, free: impl Fn() -> u64 + Send + 'static) -> Result<Self, Halt> {
        if free() < SPARE {
            return Err(Halt::Full);
        }
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        let samples = settle(&mut file)?;
        file.seek(SeekFrom::End(0))?;
        let free = Box::new(free);
        Ok(Self { file, samples, free, unchecked: 0, bytes: Vec::new(), slowest: Duration::ZERO })
    }

    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// 조각 하나를 바로 파일에 적는다. 모아 두면 앱이 갑자기 끝날 때 없어진다. 실패하면 이 조각은 조금도 남지 않는다.
    pub fn append(&mut self, chunk: &[f32]) -> Result<(), Halt> {
        if self.samples + chunk.len() as u64 > WAV_MOST {
            return Err(Halt::Full);
        }
        self.bytes.clear();
        encode_pcm(chunk, &mut self.bytes);
        self.unchecked += self.bytes.len() as u64;
        if self.unchecked >= CHECK {
            self.unchecked = 0;
            if (self.free)() < SPARE {
                return Err(Halt::Full);
            }
        }
        let started = Instant::now();
        if let Err(e) = self.file.write_all(&self.bytes) {
            self.rewind();
            return Err(e.into());
        }
        self.slowest = self.slowest.max(started.elapsed());
        self.samples += chunk.len() as u64;
        Ok(())
    }

    /// 앞부분만 적힌 조각을 지우고 다음에 적을 자리로 돌아간다. 지우지 못해도 `mend`가 온전한 샘플까지만 센다.
    fn rewind(&mut self) {
        let end = size(self.samples);
        let _ = self.file.set_len(end).and_then(|()| self.file.seek(SeekFrom::Start(end)));
    }

    /// 머리의 길이를 고친다. 돌려준 파일을 `sync_all`하면 휴대폰이 꺼져도 남는다. 오래 걸릴 수 있어 듣는 스레드에서는 하지 않는다.
    pub fn finish(mut self) -> io::Result<File> {
        write_header(&mut self.file, self.samples)?;
        Ok(self.file)
    }
}

/// 샘플 `samples`개가 든 파일의 크기.
fn size(samples: u64) -> u64 {
    WAV_HEADER as u64 + 2 * samples
}

/// 파일의 크기가 `bytes`일 때 든 샘플의 수.
fn samples_in(bytes: u64) -> u64 {
    bytes.saturating_sub(WAV_HEADER as u64) / 2
}

fn write_header(file: &mut File, samples: u64) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&wav_header(samples))
}

/// 파일의 크기에 맞춰 머리를 고치고 샘플의 수를 돌려준다. 이 앱이 적은 WAV가 아니면 고치지 않고 실패한다.
fn settle(file: &mut File) -> io::Result<u64> {
    let bytes = file.metadata()?.len();
    let samples = samples_in(bytes);
    let expected = wav_header(samples);
    let mut header = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.take(WAV_HEADER as u64).read_to_end(&mut header)?;
    // 만들자마자 끝나면 머리도 다 적히지 않는다. 길이를 적는 두 자리는 지난번의 값일 수 있다.
    let same = |at: usize| (4..8).contains(&at) || (40..44).contains(&at) || header[at] == expected[at];
    if !(0..header.len()).all(same) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a recording of this app"));
    }
    if header != expected {
        write_header(file, samples)?;
    }
    if bytes != size(samples) {
        file.set_len(size(samples))?;
    }
    Ok(samples)
}

/// 적는 도중에 끝난 파일도 끝까지 읽을 수 있게 머리를 고치고, 든 샘플의 수를 돌려준다. 적고 있는 파일에는 부르지 않는다.
pub fn mend(path: &Path) -> io::Result<u64> {
    settle(&mut OpenOptions::new().read(true).write(true).open(path)?)
}

/// 앞의 `samples`개만 남기고 잘라 낸다. 이미 그보다 짧으면 그대로 둔다.
pub fn cut(path: &Path, samples: u64) -> io::Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    if settle(&mut file)? > samples {
        file.set_len(size(samples))?;
        write_header(&mut file, samples)?;
    }
    Ok(())
}

/// 녹음 파일에 든 샘플의 수. 머리를 보지 않고 크기로 구한다. 파일이 없으면 0이다.
pub fn length(path: &Path) -> u64 {
    path.metadata().map_or(0, |file| samples_in(file.len()))
}

/// 녹음 파일의 길이. 파일이 없으면 0이다.
pub fn length_ms(path: &Path) -> u64 {
    samples_to_ms(length(path) as usize)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
    };

    use tempfile::tempdir;
    use verbatim_core::audio::decode_wav;

    use super::*;

    const PLENTY: fn() -> u64 = || u64::MAX;

    /// 16비트로 정확히 적을 수 있는, 자리마다 다른 소리.
    fn sound(from: usize, len: usize) -> Vec<f32> {
        (from..from + len)
            .map(|i| (i % 60_000) as f32 / 32768.0 - 0.9)
            .map(|x| (x * 32768.0).round() / 32768.0)
            .collect()
    }

    fn read(path: &Path) -> Vec<f32> {
        decode_wav(&fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn the_sound_is_appended_to_the_same_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("1.wav");
        for (round, from) in [(1, 0), (2, 1024)] {
            let mut tape = Tape::open(&path, PLENTY).unwrap();
            assert_eq!(tape.samples(), from as u64);
            tape.append(&sound(from, 512)).unwrap();
            tape.append(&sound(from + 512, 512)).unwrap();
            tape.finish().unwrap().sync_all().unwrap();
            assert_eq!(read(&path), sound(0, 1024 * round));
        }
        assert_eq!(length_ms(&path), 128);
        assert_eq!(length_ms(&dir.path().join("2.wav")), 0);
    }

    #[test]
    fn a_chunk_that_was_written_in_part_leaves_no_gap() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("1.wav");
        let mut tape = Tape::open(&path, PLENTY).unwrap();
        tape.append(&sound(0, 512)).unwrap();
        // 샘플의 가운데까지 적고 실패했다.
        tape.file.write_all(&[1, 2, 3]).unwrap();
        tape.rewind();
        tape.append(&sound(512, 512)).unwrap();
        tape.finish().unwrap();
        assert_eq!(read(&path), sound(0, 1024));
    }

    #[test]
    fn a_file_that_was_not_closed_is_read_to_the_end() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("1.wav");
        // 처음 적다가 끊긴 것과, 이어 적다가 끊긴 것.
        for round in 1..=2 {
            let mut tape = Tape::open(&path, PLENTY).unwrap();
            tape.append(&sound(512 * (round - 1), 512)).unwrap();
            drop(tape);
            assert_ne!(read(&path).len(), 512 * round, "the header has the old length");
            assert_eq!(mend(&path).unwrap(), 512 * round as u64);
            assert_eq!(read(&path), sound(0, 512 * round));
        }
        // 샘플의 가운데에서 끊겼다.
        let whole = fs::read(&path).unwrap();
        fs::write(&path, &whole[..whole.len() - 1]).unwrap();
        assert_eq!((length_ms(&path), mend(&path).unwrap()), (63, 1023));
        assert_eq!(read(&path), sound(0, 1023));
        // 머리도 다 적지 못했다.
        fs::write(&path, &whole[..20]).unwrap();
        assert_eq!((length_ms(&path), mend(&path).unwrap()), (0, 0));
        assert!(read(&path).is_empty());
        fs::write(&path, []).unwrap();
        let mut tape = Tape::open(&path, PLENTY).unwrap();
        tape.append(&sound(0, 512)).unwrap();
        tape.finish().unwrap();
        assert_eq!(read(&path), sound(0, 512));
    }

    #[test]
    fn only_what_was_added_is_cut() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("1.wav");
        let mut tape = Tape::open(&path, PLENTY).unwrap();
        tape.append(&sound(0, 2048)).unwrap();
        // 적기를 마치지 못한 파일도 자른다.
        drop(tape);
        cut(&path, 4096).unwrap();
        assert_eq!(read(&path), sound(0, 2048));
        cut(&path, 512).unwrap();
        assert_eq!(read(&path), sound(0, 512));
        assert!(cut(&dir.path().join("2.wav"), 0).is_err());
    }

    #[test]
    fn a_file_of_another_kind_is_left_alone() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("1.wav");
        let other = vec![7; 100];
        fs::write(&path, &other).unwrap();
        assert!(matches!(Tape::open(&path, PLENTY), Err(Halt::Failed(_))));
        assert!(mend(&path).is_err() && cut(&path, 0).is_err());
        assert_eq!(fs::read(&path).unwrap(), other);
    }

    #[test]
    fn the_recording_stops_before_the_space_runs_out() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("1.wav");
        let left = Arc::new(AtomicU64::new(SPARE - 1));
        let free = |left: &Arc<AtomicU64>| {
            let left = left.clone();
            move || left.load(Ordering::Relaxed)
        };
        assert!(matches!(Tape::open(&path, free(&left)), Err(Halt::Full)));
        assert!(!path.exists());

        left.store(SPARE, Ordering::Relaxed);
        let mut tape = Tape::open(&path, free(&left)).unwrap();
        left.store(0, Ordering::Relaxed);
        let chunk = sound(0, 1 << 16);
        let written = (0..).take_while(|_| tape.append(&chunk).is_ok()).count();
        // 1 MiB마다 본다. 마지막 조각은 적지 않았다.
        assert_eq!((written, tape.samples()), (7, 7 << 16));
        tape.finish().unwrap();
        assert_eq!(read(&path).len(), 7 << 16);
    }
}
