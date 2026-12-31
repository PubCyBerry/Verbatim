//! 마이크의 소리를 16 kHz 모노로 받는다. 표본화 주파수와 채널은 Windows가 바꿔 준다.

use std::{collections::VecDeque, ptr, slice};

use verbatim_core::audio::{CHUNK_SAMPLES, SAMPLE_RATE};
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE, WAIT_OBJECT_0},
        Media::{
            Audio::{
                AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED,
                AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
                IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eCapture, eConsole,
            },
            Multimedia::WAVE_FORMAT_IEEE_FLOAT,
        },
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance},
            Threading::{CreateEventW, WaitForSingleObject},
        },
    },
    core::{Error, HRESULT, HSTRING},
};

use crate::com::Com;

/// 이만큼(ms) 소리가 오지 않으면 마이크가 멈춘 것으로 본다.
const SILENT_MS: u32 = 2_000;
/// 시스템이 모아 두는 소리의 길이(100 ns). 받는 스레드가 잠시 늦어도 빠지지 않는다.
const BUFFER: i64 = 5_000_000;

/// 고른 마이크나 처음 값으로 정한 마이크가 없을 때의 오류(`ERROR_NOT_FOUND`).
const NOT_FOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);

/// 마이크를 쓸 수 없는 까닭.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// 연결된 마이크가 없거나 쓰는 도중에 빠졌다.
    Missing,
    /// Windows의 설정에서 마이크를 막아 두었다.
    Forbidden,
    /// 다른 앱이 혼자 쓰고 있다.
    Busy,
    /// Windows의 소리 기능이 멈췄거나 소리가 오지 않는다.
    Stopped,
    Other(String),
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        Self::from(error.code())
    }
}

impl From<HRESULT> for Trouble {
    fn from(code: HRESULT) -> Self {
        match code {
            NOT_FOUND | AUDCLNT_E_DEVICE_INVALIDATED => Self::Missing,
            E_ACCESSDENIED => Self::Forbidden,
            AUDCLNT_E_DEVICE_IN_USE => Self::Busy,
            AUDCLNT_E_SERVICE_NOT_RUNNING => Self::Stopped,
            other => Self::Other(format!("{:#010x}", other.0)),
        }
    }
}

/// 켜져 있는 마이크. 만든 스레드에서만 쓴다. 버리면 꺼진다.
pub struct Microphone {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    arrived: Event,
    chunks: Chunks,
    _com: Com,
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: `open`이 만든 것을 한 번 닫는다.
        drop(unsafe { CloseHandle(self.0) });
    }
}

impl Microphone {
    /// 마이크를 켠다. `device`가 없으면 Windows에서 고른 마이크다.
    pub fn open(device: Option<&str>) -> Result<Self, Trouble> {
        let com = Com::open()?;
        // SAFETY: 받은 것은 모두 참조를 세는 COM 객체이고, 형식은 부르는 동안에만 읽는다.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device: IMMDevice = match device {
                Some(id) => devices.GetDevice(&HSTRING::from(id))?,
                None => devices.GetDefaultAudioEndpoint(eCapture, eConsole)?,
            };
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let bytes = size_of::<f32>() as u16;
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
                nChannels: 1,
                nSamplesPerSec: SAMPLE_RATE as u32,
                nAvgBytesPerSec: SAMPLE_RATE as u32 * u32::from(bytes),
                nBlockAlign: bytes,
                wBitsPerSample: bytes * 8,
                cbSize: 0,
            };
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &format, None)?;
            let arrived = Event(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(arrived.0)?;
            let capture = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture, arrived, chunks: Chunks::default(), _com: com })
        }
    }

    /// 조각 `count`개가 모일 때까지 기다린다.
    pub fn next(&mut self, count: usize) -> Result<Vec<f32>, Trouble> {
        loop {
            if let Some(samples) = self.chunks.take(count) {
                return Ok(samples);
            }
            // SAFETY: 이벤트는 `self`가 살아 있는 동안 열려 있다.
            if unsafe { WaitForSingleObject(self.arrived.0, SILENT_MS) } != WAIT_OBJECT_0 {
                return Err(Trouble::Stopped);
            }
            self.drain()?;
        }
    }

    /// 와 있는 소리를 모두 옮긴다.
    fn drain(&mut self) -> Result<(), Trouble> {
        // SAFETY: `GetBuffer`가 준 자리를 `ReleaseBuffer`까지만 읽는다. 형식은 `open`에서 f32 한 채널로 정했다.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                // 소리가 없다고 알리면 자리에 든 값은 쓸 수 없다.
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    self.chunks.0.extend(std::iter::repeat_n(0.0, frames as usize));
                } else {
                    self.chunks.0.extend(slice::from_raw_parts(data.cast::<f32>(), frames as usize));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        // SAFETY: 켠 것을 끄기만 한다.
        drop(unsafe { self.client.Stop() });
    }
}

/// 받은 크기와 상관없이 정해진 조각으로 나눈다.
#[derive(Debug, Default)]
struct Chunks(VecDeque<f32>);

impl Chunks {
    fn take(&mut self, count: usize) -> Option<Vec<f32>> {
        let length = count * CHUNK_SAMPLES;
        (self.0.len() >= length).then(|| self.0.drain(..length).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_is_given_in_whole_chunks_and_in_order() {
        let mut chunks = Chunks::default();
        let (mut sent, mut got) = (0, Vec::new());
        // Windows는 10 ms씩 준다.
        for _ in 0..40 {
            chunks.0.extend((sent..sent + 160).map(|i| i as f32));
            sent += 160;
            while let Some(chunk) = chunks.take(2) {
                assert_eq!(chunk.len(), 2 * CHUNK_SAMPLES);
                got.extend(chunk);
            }
        }
        assert!(sent - got.len() < 2 * CHUNK_SAMPLES);
        assert!(got.iter().enumerate().all(|(i, value)| *value == i as f32));
    }

    #[test]
    fn errors_tell_what_to_do() {
        assert_eq!(Trouble::from(E_ACCESSDENIED), Trouble::Forbidden);
        assert_eq!(Trouble::from(AUDCLNT_E_DEVICE_INVALIDATED), Trouble::Missing);
        assert_eq!(Trouble::from(NOT_FOUND), Trouble::Missing);
        assert_eq!(Trouble::from(HRESULT(0x8889_0008_u32 as i32)), Trouble::Other("0x88890008".into()));
    }
}
