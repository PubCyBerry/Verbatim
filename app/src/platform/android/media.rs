//! NDK의 추출기와 복호기로 음성 파일을 푼다.
//!
//! 추출기는 파일에서 압축된 조각을 꺼내고, 복호기는 그것을 소리로 바꾼다. 둘 다 시스템의 다른 프로세스에서 돌므로 망가진 파일이 앱을
//! 끝내지 않는다. WAV와 FLAC은 추출기가 푼 소리를 바로 준다.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fs::File,
    io::{self, Seek},
    mem,
    os::fd::AsRawFd,
    ptr::{self, NonNull},
    slice,
    time::{Duration, Instant},
};

use verbatim_core::audio::SAMPLE_RATE;
use verbatim_engine::{error, info};

use crate::sound::{Ended, Mono, SoundError, SoundSource, Step, ending, to_floats};

/// 입력도 출력도 없이 이만큼 지나면 깨진 파일로 본다.
const STALLED: Duration = Duration::from_secs(10);

/// 할 일이 없을 때 복호기의 소리를 한 번에 기다리는 시간(µs).
const WAIT_US: i64 = 10_000;

/// 압축된 조각 하나의 가장 큰 크기. 망가진 파일에 적힌 크기로 메모리를 모두 잡지 않게 한다.
const LARGEST: usize = 16 << 20;

/// 복호기는 버퍼의 번호를 줄 자리에 양수인 오류도 준다(1100과 1101). 버퍼의 수는 여기에 미치지 않는다.
const FIRST_ERROR: isize = 1100;
const TRY_AGAIN: isize = -1;
const FORMAT_CHANGED: isize = -2;
const BUFFERS_CHANGED: isize = -3;

const END_OF_STREAM: u32 = 4;

/// `AudioFormat.ENCODING_PCM_16BIT`. 형식에 적혀 있지 않으면 이것이다.
const PCM_16BIT: i32 = 2;

const MIME: &CStr = c"mime";

#[repr(C)]
#[derive(Default)]
struct BufferInfo {
    offset: i32,
    size: i32,
    time_us: i64,
    flags: u32,
}

#[link(name = "mediandk")]
unsafe extern "C" {
    fn AMediaExtractor_new() -> *mut c_void;
    fn AMediaExtractor_delete(extractor: *mut c_void) -> c_int;
    fn AMediaExtractor_setDataSourceFd(extractor: *mut c_void, fd: c_int, offset: i64, length: i64) -> c_int;
    fn AMediaExtractor_getFileFormat(extractor: *mut c_void) -> *mut c_void;
    fn AMediaExtractor_getTrackCount(extractor: *mut c_void) -> usize;
    fn AMediaExtractor_getTrackFormat(extractor: *mut c_void, track: usize) -> *mut c_void;
    fn AMediaExtractor_selectTrack(extractor: *mut c_void, track: usize) -> c_int;
    fn AMediaExtractor_getSampleSize(extractor: *mut c_void) -> isize;
    fn AMediaExtractor_readSampleData(extractor: *mut c_void, buffer: *mut u8, capacity: usize) -> isize;
    fn AMediaExtractor_getSampleTime(extractor: *mut c_void) -> i64;
    fn AMediaExtractor_advance(extractor: *mut c_void) -> bool;

    fn AMediaCodec_createCodecByName(name: *const c_char) -> *mut c_void;
    fn AMediaCodec_createDecoderByType(mime: *const c_char) -> *mut c_void;
    fn AMediaCodec_delete(codec: *mut c_void) -> c_int;
    fn AMediaCodec_configure(
        codec: *mut c_void,
        format: *const c_void,
        surface: *mut c_void,
        crypto: *mut c_void,
        flags: u32,
    ) -> c_int;
    fn AMediaCodec_start(codec: *mut c_void) -> c_int;
    fn AMediaCodec_stop(codec: *mut c_void) -> c_int;
    fn AMediaCodec_dequeueInputBuffer(codec: *mut c_void, timeout_us: i64) -> isize;
    fn AMediaCodec_getInputBuffer(codec: *mut c_void, index: usize, size: *mut usize) -> *mut u8;
    fn AMediaCodec_queueInputBuffer(
        codec: *mut c_void,
        index: usize,
        offset: i64,
        size: usize,
        time_us: u64,
        flags: u32,
    ) -> c_int;
    fn AMediaCodec_dequeueOutputBuffer(codec: *mut c_void, info: *mut BufferInfo, timeout_us: i64) -> isize;
    fn AMediaCodec_getOutputBuffer(codec: *mut c_void, index: usize, size: *mut usize) -> *mut u8;
    fn AMediaCodec_releaseOutputBuffer(codec: *mut c_void, index: usize, render: bool) -> c_int;
    fn AMediaCodec_getOutputFormat(codec: *mut c_void) -> *mut c_void;
    fn AMediaCodec_getName(codec: *mut c_void, name: *mut *mut c_char) -> c_int;
    fn AMediaCodec_releaseName(codec: *mut c_void, name: *mut c_char);

    fn AMediaFormat_delete(format: *mut c_void) -> c_int;
    fn AMediaFormat_getInt32(format: *mut c_void, name: *const c_char, value: *mut i32) -> bool;
    fn AMediaFormat_getInt64(format: *mut c_void, name: *const c_char, value: *mut i64) -> bool;
    fn AMediaFormat_getString(format: *mut c_void, name: *const c_char, value: *mut *const c_char) -> bool;
    fn AMediaFormat_setInt32(format: *mut c_void, name: *const c_char, value: i32);
}

/// 음성 파일을 연다. 첫 소리가 나올 때까지 풀어 보므로, 풀 수 없는 파일은 여기에서 오류가 된다. UI 스레드에서 부르지 않는다.
///
/// 앞뒤로 옮겨 다니며 읽을 수 있는 파일이어야 한다.
pub fn open_sound(file: File) -> Result<Box<dyn SoundSource>, SoundError> {
    Ok(Box::new(SoundFile::open(file)?))
}

struct SoundFile {
    extractor: Extractor,
    /// 추출기가 푼 소리를 바로 주면 `None`.
    decoder: Option<Codec>,
    /// 추출기는 fd를 복제해 쓰지만, 다 풀 때까지 파일을 함께 갖고 있는다.
    _file: File,
    told: Option<Duration>,
    /// 적힌 길이가 어림한 값인지 여부.
    estimated: bool,
    /// 소리가 적힌 방법(`AudioFormat.ENCODING_PCM_*`).
    encoding: i32,
    mono: Mono,
    /// 여는 동안 풀어 둔 소리.
    first: Vec<f32>,
    /// 받은 바이트를 바꾼 것. 다시 쓰려고 갖고 있는다.
    floats: Vec<f32>,
    /// 추출기에서 읽은 조각과, 그 가운데 복호기에 넣은 바이트 수.
    packet: Vec<u8>,
    sent: usize,
    time_us: u64,
    /// 조각을 나눠 넣어도 되는지 여부.
    divisible: bool,
    /// 파일의 끝을 복호기에 알렸는지 여부.
    fed: bool,
    ended: Option<Ended>,
}

/// 풀다가 생긴 문제. 로그에만 적는다.
struct Fault(&'static str, i64);

/// 한 걸음의 결과.
enum Turn {
    Moved,
    /// 넣지도 받지도 못했다.
    Waited,
    Finished,
}

impl SoundFile {
    fn open(mut file: File) -> Result<Self, SoundError> {
        let io = |e: io::Error| SoundError::Io(e.to_string());
        // pipe처럼 옮겨 다닐 수 없는 것은 추출기가 읽지 못한다.
        file.rewind().map_err(io)?;
        let length = file.metadata().map_err(io)?.len();
        let extractor = Extractor::open(&file, length)?;
        let (track, format, mime) = extractor.sound_track()?;
        extractor.select(track).map_err(|_| SoundError::Broken)?;
        let told = format.int64(c"durationUs").and_then(|us| u64::try_from(us).ok()).map(Duration::from_micros);
        let container = extractor.container();
        // 두 형식에는 길이가 적혀 있지 않을 수 있어, 추출기가 파일의 크기와 비트율로 어림한다.
        let estimated = [c"audio/mpeg", c"audio/aac-adts"].contains(&container.as_c_str());
        let (mut mono, mut encoding, mut decoder) = (Mono::default(), PCM_16BIT, None);
        if mime.as_c_str() == c"audio/raw" {
            let (rate, channels) = format.shape().ok_or(SoundError::Broken)?;
            if !mono.set_shape(rate, channels, &mut Vec::new()) {
                return Err(SoundError::Broken);
            }
            // Matroska의 추출기는 샘플의 형식을 적지 않고 비트 수만 적는다. 부호와 바이트의 순서를 알 수 없으므로 16비트만 읽는다.
            let bits = format.int32(c"bits-per-sample").unwrap_or(16);
            if format.int32(c"pcm-encoding").is_none() && bits != 16 {
                return Err(SoundError::NoDecoder(format!("audio/raw, {bits} bits")));
            }
            encoding = format.encoding();
        } else {
            // 5.1채널은 복호기가 말소리의 크기를 맞춰 둘로 섞게 한다.
            format.set_int32(c"max-output-channel-count", 2);
            let codec = Codec::open(&mime, &format);
            decoder = Some(codec.ok_or_else(|| SoundError::NoDecoder(mime.to_string_lossy().into_owned()))?);
        }
        let name = decoder.as_ref().map_or_else(|| "none".to_owned(), Codec::name);
        info!("Verbatim", "sound opened: {mime:?} in {container:?}, decoder={name}, told={told:?}");
        let mut sound = Self {
            extractor,
            decoder,
            _file: file,
            told,
            estimated,
            encoding,
            mono,
            first: Vec::new(),
            floats: Vec::new(),
            packet: Vec::new(),
            sent: 0,
            time_us: 0,
            divisible: mime.as_bytes().starts_with(b"audio/g711-"),
            fed: false,
            ended: None,
        };
        let mut first = Vec::new();
        sound.decode(&mut first, 1);
        match sound.ended {
            Some(Ended::Whole) if first.is_empty() => Err(SoundError::NoTrack),
            Some(_) if first.is_empty() => Err(SoundError::Broken),
            _ => Ok(Self { first, ..sound }),
        }
    }

    /// `wanted`개쯤 풀거나 파일이 끝날 때까지 이어 간다.
    fn decode(&mut self, out: &mut Vec<f32>, wanted: usize) {
        let enough = out.len() + wanted;
        let mut moved = Instant::now();
        while out.len() < enough {
            let turn = if self.decoder.is_some() { self.decode_packet(out) } else { self.copy_packet(out) };
            let fault = match turn {
                Ok(Turn::Moved) => {
                    moved = Instant::now();
                    continue;
                }
                Ok(Turn::Waited) if moved.elapsed() < STALLED => continue,
                Ok(Turn::Waited) => Some(Fault("stalled", 0)),
                Ok(Turn::Finished) => None,
                Err(fault) => Some(fault),
            };
            self.mono.finish(out);
            let ended = match fault {
                Some(Fault(what, code)) => {
                    error!("Verbatim", "the sound stopped: {what} {code}");
                    Ended::Cut
                }
                None => ending(self.mono.samples, self.told, self.estimated),
            };
            info!("Verbatim", "sound decoded: {} samples, {ended:?}, told={:?}", self.mono.samples, self.told);
            self.ended = Some(ended);
            return;
        }
    }

    /// 다음 조각을 `packet`에 읽는다. 더 없으면 false.
    fn next_packet(&mut self) -> Result<bool, Fault> {
        self.packet.clear();
        self.sent = 0;
        while self.packet.is_empty() {
            let Some(size) = self.extractor.packet_size()? else { return Ok(false) };
            self.packet.resize(size, 0);
            let read = self.extractor.read(&mut self.packet)?;
            self.packet.truncate(read);
            self.time_us = self.extractor.time_us();
            self.extractor.advance();
        }
        Ok(true)
    }

    /// 추출기가 바로 준 소리를 옮긴다.
    fn copy_packet(&mut self, out: &mut Vec<f32>) -> Result<Turn, Fault> {
        if !self.next_packet()? {
            return Ok(Turn::Finished);
        }
        self.floats.clear();
        if !to_floats(&self.packet, self.encoding, &mut self.floats) {
            return Err(Fault("unknown encoding", self.encoding.into()));
        }
        self.mono.feed(&self.floats, out);
        Ok(Turn::Moved)
    }

    /// 복호기의 빈 버퍼를 모두 채운다. 하나라도 채웠으면 true. 하나씩 넣고 기다리면 복호기가 쉬는 시간이 길어진다.
    fn give_packets(&mut self) -> Result<bool, Fault> {
        let mut gave = false;
        while !self.fed {
            let ended = self.sent == self.packet.len() && !self.next_packet()?;
            let codec = self.decoder.as_ref().expect("only compressed sound comes here");
            let Some(index) = codec.input()? else { break };
            gave = true;
            if ended {
                codec.queue(index, 0, 0, END_OF_STREAM)?;
                self.fed = true;
                break;
            }
            // SAFETY: 이 버퍼는 `queue`로 돌려줄 때까지 여기에서만 쓴다.
            let buffer = unsafe { codec.input_buffer(index) }?;
            let rest = &self.packet[self.sent..];
            // 압축된 조각은 나눌 수 없다. 전화용 WAV는 샘플마다 따로 풀리므로 나눠 넣어도 된다.
            if rest.len() > buffer.len() && !self.divisible {
                return Err(Fault("a packet is too large", rest.len() as i64));
            }
            let size = rest.len().min(buffer.len());
            buffer[..size].copy_from_slice(&rest[..size]);
            codec.queue(index, size, self.time_us, 0)?;
            self.sent += size;
        }
        Ok(gave)
    }

    /// 압축된 조각을 넣고, 나온 소리가 있으면 옮긴다.
    fn decode_packet(&mut self, out: &mut Vec<f32>) -> Result<Turn, Fault> {
        let moved = self.give_packets()?;
        let codec = self.decoder.as_ref().expect("only compressed sound comes here");
        let mut info = BufferInfo::default();
        let index = match codec.output(&mut info, if moved { 0 } else { WAIT_US })? {
            Output::Nothing => return Ok(if moved { Turn::Moved } else { Turn::Waited }),
            Output::Format => {
                self.read_format(out)?;
                return Ok(Turn::Moved);
            }
            Output::Sound(index) => index,
        };
        if info.size > 0 {
            if self.mono.is_unset() {
                self.read_format(out)?;
            }
            let codec = self.decoder.as_ref().expect("it was open above");
            // SAFETY: 이 버퍼는 아래의 `release`로 돌려줄 때까지 바뀌지 않는다.
            let heard = unsafe { codec.output_buffer(index, &info) }?;
            self.floats.clear();
            if !to_floats(heard, self.encoding, &mut self.floats) {
                return Err(Fault("unknown encoding", self.encoding.into()));
            }
            self.mono.feed(&self.floats, out);
        }
        self.decoder.as_ref().expect("it was open above").release(index)?;
        Ok(if info.flags & END_OF_STREAM != 0 { Turn::Finished } else { Turn::Moved })
    }

    /// 나올 소리의 속도와 채널 수를 복호기에서 읽는다. 추출기가 적은 값은 HE-AAC에서 절반이고 Opus에서 원래 속도라 믿을 수 없다.
    fn read_format(&mut self, out: &mut Vec<f32>) -> Result<(), Fault> {
        let codec = self.decoder.as_ref().expect("only a decoder has an output format");
        let format = codec.output_format().ok_or(Fault("no output format", 0))?;
        let (rate, channels) = format.shape().ok_or(Fault("no rate in the output format", 0))?;
        self.encoding = format.encoding();
        if self.mono.set_shape(rate, channels, out) { Ok(()) } else { Err(Fault("a strange rate", rate.into())) }
    }
}

impl SoundSource for SoundFile {
    fn length_ms(&self) -> Option<u64> {
        self.told.map(|told| told.as_millis() as u64)
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Step {
        out.append(&mut mem::take(&mut self.first));
        if self.ended.is_none() {
            self.decode(out, SAMPLE_RATE);
        }
        self.ended.map_or(Step::More, Step::Done)
    }
}

struct Format(NonNull<c_void>);

impl Format {
    /// # Safety
    ///
    /// `raw`는 지울 책임이 넘어온 AMediaFormat이거나 null이다.
    unsafe fn own(raw: *mut c_void) -> Option<Self> {
        NonNull::new(raw).map(Self)
    }

    fn int32(&self, key: &CStr) -> Option<i32> {
        let mut value = 0;
        // SAFETY: 형식은 살아 있고, 값을 적을 자리를 넘긴다.
        unsafe { AMediaFormat_getInt32(self.0.as_ptr(), key.as_ptr(), &mut value) }.then_some(value)
    }

    fn int64(&self, key: &CStr) -> Option<i64> {
        let mut value = 0;
        // SAFETY: 위와 같다.
        unsafe { AMediaFormat_getInt64(self.0.as_ptr(), key.as_ptr(), &mut value) }.then_some(value)
    }

    fn string(&self, key: &CStr) -> Option<CString> {
        let mut value = ptr::null();
        // SAFETY: 받은 글은 다음에 부를 때까지 형식이 갖고 있으므로 바로 복사한다.
        unsafe {
            let found = AMediaFormat_getString(self.0.as_ptr(), key.as_ptr(), &mut value);
            (found && !value.is_null()).then(|| CStr::from_ptr(value).to_owned())
        }
    }

    fn set_int32(&self, key: &CStr, value: i32) {
        // SAFETY: 형식은 살아 있고, 이름은 복사된다.
        unsafe { AMediaFormat_setInt32(self.0.as_ptr(), key.as_ptr(), value) }
    }

    /// 속도와 채널 수.
    fn shape(&self) -> Option<(u32, usize)> {
        let rate = u32::try_from(self.int32(c"sample-rate")?).ok()?;
        Some((rate, usize::try_from(self.int32(c"channel-count")?).ok()?))
    }

    fn encoding(&self) -> i32 {
        self.int32(c"pcm-encoding").unwrap_or(PCM_16BIT)
    }
}

impl Drop for Format {
    fn drop(&mut self) {
        // SAFETY: 이 값만 갖고 있고 한 번만 지운다.
        unsafe { AMediaFormat_delete(self.0.as_ptr()) };
    }
}

struct Extractor(NonNull<c_void>);

// SAFETY: 어느 스레드에서든 부를 수 있고, 한 번에 한 곳에서만 부른다.
unsafe impl Send for Extractor {}

impl Extractor {
    fn open(file: &File, length: u64) -> Result<Self, SoundError> {
        // SAFETY: 만든 것을 바로 갖는다.
        let extractor = Self(NonNull::new(unsafe { AMediaExtractor_new() }).ok_or(SoundError::NotSound)?);
        let length = i64::try_from(length).unwrap_or(i64::MAX);
        // SAFETY: fd는 부르는 동안 열려 있고, 추출기는 복제해서 쓴다.
        let status = unsafe { AMediaExtractor_setDataSourceFd(extractor.0.as_ptr(), file.as_raw_fd(), 0, length) };
        if status == 0 {
            return Ok(extractor);
        }
        info!("Verbatim", "the file is not a sound: {status}");
        Err(SoundError::NotSound)
    }

    /// 파일 전체의 형식. 적혀 있지 않으면 빈 글이다.
    fn container(&self) -> CString {
        // SAFETY: 받은 형식은 지울 책임이 넘어온다.
        let format = unsafe { Format::own(AMediaExtractor_getFileFormat(self.0.as_ptr())) };
        format.and_then(|format| format.string(MIME)).unwrap_or_default()
    }

    /// 첫 번째 소리 트랙의 번호, 형식, 종류.
    fn sound_track(&self) -> Result<(usize, Format, CString), SoundError> {
        // SAFETY: 추출기는 살아 있다.
        let count = unsafe { AMediaExtractor_getTrackCount(self.0.as_ptr()) };
        // 뒤가 잘려 목차가 없는 m4a는 열리지만 트랙이 하나도 없다.
        let missing = if count == 0 { SoundError::Broken } else { SoundError::NoTrack };
        let mut tracks = (0..count).filter_map(|track| {
            // SAFETY: 번호는 트랙의 수보다 작고, 받은 형식은 지울 책임이 넘어온다.
            let format = unsafe { Format::own(AMediaExtractor_getTrackFormat(self.0.as_ptr(), track)) }?;
            let mime = format.string(MIME)?;
            mime.as_bytes().starts_with(b"audio/").then_some((track, format, mime))
        });
        tracks.next().ok_or(missing)
    }

    fn select(&self, track: usize) -> Result<(), Fault> {
        // SAFETY: 추출기는 살아 있다.
        check("select", unsafe { AMediaExtractor_selectTrack(self.0.as_ptr(), track) })
    }

    /// 지금 조각의 크기. 파일의 끝이거나 읽다가 오류가 났으면 `None`이고, 둘은 구별되지 않는다([`ending`]).
    fn packet_size(&self) -> Result<Option<usize>, Fault> {
        // SAFETY: 추출기는 살아 있다.
        let size = unsafe { AMediaExtractor_getSampleSize(self.0.as_ptr()) };
        match usize::try_from(size) {
            Ok(size) if size > LARGEST => Err(Fault("a packet is too large", size as i64)),
            Ok(size) => Ok(Some(size)),
            Err(_) => Ok(None),
        }
    }

    /// 지금 조각을 읽고 읽은 바이트 수를 돌려준다. 크기를 이미 물었으므로 여기에서 -1은 끝이 아니라 오류다.
    fn read(&self, buffer: &mut [u8]) -> Result<usize, Fault> {
        // SAFETY: 버퍼의 크기를 함께 넘긴다.
        let read = unsafe { AMediaExtractor_readSampleData(self.0.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
        usize::try_from(read).ok().filter(|&read| read <= buffer.len()).ok_or(Fault("read", read as i64))
    }

    fn time_us(&self) -> u64 {
        // SAFETY: 추출기는 살아 있다.
        unsafe { AMediaExtractor_getSampleTime(self.0.as_ptr()) }.max(0) as u64
    }

    /// 다음 조각으로 간다. 갈 수 없으면 다음에 크기를 물을 때 드러난다.
    fn advance(&self) {
        // SAFETY: 추출기는 살아 있다.
        unsafe { AMediaExtractor_advance(self.0.as_ptr()) };
    }
}

impl Drop for Extractor {
    fn drop(&mut self) {
        // SAFETY: 이 값만 갖고 있고 한 번만 지운다.
        unsafe { AMediaExtractor_delete(self.0.as_ptr()) };
    }
}

enum Output {
    Nothing,
    /// 나올 소리의 형식이 정해졌거나 바뀌었다.
    Format,
    Sound(usize),
}

/// 시작한 복호기.
struct Codec(NonNull<c_void>);

// SAFETY: 어느 스레드에서든 부를 수 있고, 한 번에 한 곳에서만 부른다.
unsafe impl Send for Codec {}

impl Codec {
    /// 구글의 복호기를 이름으로 먼저 연다. 종류로 열면 제조사의 복호기가 골라져 기기마다 끝을 다루는 방법이 다를 수 있다.
    fn open(mime: &CStr, format: &Format) -> Option<Self> {
        let named = match mime.to_bytes() {
            b"audio/mp4a-latm" => Some(c"c2.android.aac.decoder"),
            b"audio/mpeg" => Some(c"c2.android.mp3.decoder"),
            b"audio/opus" => Some(c"c2.android.opus.decoder"),
            b"audio/vorbis" => Some(c"c2.android.vorbis.decoder"),
            b"audio/flac" => Some(c"c2.android.flac.decoder"),
            b"audio/3gpp" => Some(c"c2.android.amrnb.decoder"),
            b"audio/amr-wb" => Some(c"c2.android.amrwb.decoder"),
            b"audio/g711-alaw" => Some(c"c2.android.g711.alaw.decoder"),
            b"audio/g711-mlaw" => Some(c"c2.android.g711.mlaw.decoder"),
            _ => None,
        };
        // SAFETY: 이름은 부르는 동안 살아 있고, 만든 것은 `start`가 바로 갖는다.
        let by_name =
            named.and_then(|name| Self::start(unsafe { AMediaCodec_createCodecByName(name.as_ptr()) }, format));
        // SAFETY: 위와 같다.
        by_name.or_else(|| Self::start(unsafe { AMediaCodec_createDecoderByType(mime.as_ptr()) }, format))
    }

    fn start(raw: *mut c_void, format: &Format) -> Option<Self> {
        let codec = Self(NonNull::new(raw)?);
        let none = ptr::null_mut();
        // SAFETY: 복호기와 형식은 살아 있고, 화면과 암호는 쓰지 않는다.
        let status = unsafe {
            match AMediaCodec_configure(raw, format.0.as_ptr(), none, none, 0) {
                0 => AMediaCodec_start(raw),
                failed => failed,
            }
        };
        if status != 0 {
            error!("Verbatim", "cannot start {}: {status}", codec.name());
        }
        (status == 0).then_some(codec)
    }

    fn name(&self) -> String {
        let mut name = ptr::null_mut();
        // SAFETY: 받은 이름을 복사한 뒤 돌려준다.
        unsafe {
            if AMediaCodec_getName(self.0.as_ptr(), &mut name) != 0 || name.is_null() {
                return "unknown".to_owned();
            }
            let copy = CStr::from_ptr(name).to_string_lossy().into_owned();
            AMediaCodec_releaseName(self.0.as_ptr(), name);
            copy
        }
    }

    /// 채워 넣을 수 있는 버퍼의 번호. 지금 없으면 `None`.
    fn input(&self) -> Result<Option<usize>, Fault> {
        // SAFETY: 복호기는 살아 있다.
        match unsafe { AMediaCodec_dequeueInputBuffer(self.0.as_ptr(), 0) } {
            TRY_AGAIN => Ok(None),
            index @ 0..FIRST_ERROR => Ok(Some(index as usize)),
            failed => Err(Fault("input", failed as i64)),
        }
    }

    /// # Safety
    ///
    /// 돌려받은 버퍼는 `queue`를 부르기 전까지만 쓰고, 같은 번호로 두 번 부르지 않는다.
    #[allow(clippy::mut_from_ref)]
    unsafe fn input_buffer(&self, index: usize) -> Result<&mut [u8], Fault> {
        let mut size = 0;
        // SAFETY: 번호는 `input`에서 받은 것이고, 받은 자리는 `size`바이트다.
        unsafe {
            let buffer = AMediaCodec_getInputBuffer(self.0.as_ptr(), index, &mut size);
            if buffer.is_null() {
                Err(Fault("no input buffer", 0))
            } else {
                Ok(slice::from_raw_parts_mut(buffer, size))
            }
        }
    }

    fn queue(&self, index: usize, size: usize, time_us: u64, flags: u32) -> Result<(), Fault> {
        // SAFETY: 번호는 `input`에서 받은 것이다.
        check("queue", unsafe { AMediaCodec_queueInputBuffer(self.0.as_ptr(), index, 0, size, time_us, flags) })
    }

    fn output(&self, info: &mut BufferInfo, timeout_us: i64) -> Result<Output, Fault> {
        // SAFETY: 복호기는 살아 있고, 값을 적을 자리를 넘긴다.
        match unsafe { AMediaCodec_dequeueOutputBuffer(self.0.as_ptr(), info, timeout_us) } {
            TRY_AGAIN | BUFFERS_CHANGED => Ok(Output::Nothing),
            FORMAT_CHANGED => Ok(Output::Format),
            index @ 0..FIRST_ERROR => Ok(Output::Sound(index as usize)),
            failed => Err(Fault("output", failed as i64)),
        }
    }

    /// # Safety
    ///
    /// 돌려받은 버퍼는 `release`를 부르기 전까지만 쓴다.
    unsafe fn output_buffer(&self, index: usize, info: &BufferInfo) -> Result<&[u8], Fault> {
        let mut size = 0;
        // SAFETY: 번호는 `output`에서 받은 것이다.
        let buffer = unsafe { AMediaCodec_getOutputBuffer(self.0.as_ptr(), index, &mut size) };
        match (usize::try_from(info.offset), usize::try_from(info.size)) {
            (Ok(from), Ok(length)) if !buffer.is_null() && from.saturating_add(length) <= size => {
                // 받은 주소는 이미 offset만큼 뒤이고, `size`는 그 앞까지 합친 크기다.
                // SAFETY: 위에서 offset과 길이의 합이 `size`를 넘지 않는 것을 보았다.
                Ok(unsafe { slice::from_raw_parts(buffer, length) })
            }
            _ => Err(Fault("no output buffer", size as i64)),
        }
    }

    fn release(&self, index: usize) -> Result<(), Fault> {
        // SAFETY: 번호는 `output`에서 받은 것이고, 화면에 그리지 않는다.
        check("release", unsafe { AMediaCodec_releaseOutputBuffer(self.0.as_ptr(), index, false) })
    }

    fn output_format(&self) -> Option<Format> {
        // SAFETY: 받은 형식은 지울 책임이 넘어온다.
        unsafe { Format::own(AMediaCodec_getOutputFormat(self.0.as_ptr())) }
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        // SAFETY: 이 값만 갖고 있고 한 번만 지운다. 시작하지 못한 복호기를 멈추면 오류만 돌아온다.
        unsafe {
            AMediaCodec_stop(self.0.as_ptr());
            AMediaCodec_delete(self.0.as_ptr());
        }
    }
}

fn check(what: &'static str, status: c_int) -> Result<(), Fault> {
    if status == 0 { Ok(()) } else { Err(Fault(what, status.into())) }
}
