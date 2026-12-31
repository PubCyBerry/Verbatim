//! 듣기 시작하고 끝낼 때의 짧은 소리.

use std::{f32::consts::TAU, sync::OnceLock};

use windows::{
    Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT},
    core::PCWSTR,
};

const RATE: u32 = 24_000;
/// 소리 하나의 길이(초)와 크기.
const LENGTH: f32 = 0.11;
const LOUDNESS: f32 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// 올라가는 소리.
    Start,
    /// 내려가는 소리.
    End,
}

/// 소리를 낸다. 끝나기를 기다리지 않는다.
pub fn play(tone: Tone) {
    static SOUNDS: OnceLock<[Vec<u8>; 2]> = OnceLock::new();
    let [start, end] = SOUNDS.get_or_init(|| [wave(520.0, 780.0), wave(780.0, 520.0)]);
    let sound = if tone == Tone::Start { start } else { end };
    // SAFETY: 소리는 프로그램이 끝날 때까지 메모리에 있다.
    _ = unsafe { PlaySoundW(PCWSTR(sound.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}

/// 높이가 `from`에서 `to`(Hz)로 이어지는 소리의 WAV. 처음과 끝은 툭 끊기지 않게 줄인다.
fn wave(from: f32, to: f32) -> Vec<u8> {
    let count = (RATE as f32 * LENGTH) as u32;
    let bytes = count * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    out.extend([1_u16, 1].map(u16::to_le_bytes).concat());
    out.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
    out.extend([2_u16, 16].map(u16::to_le_bytes).concat());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    let mut phase = 0.0;
    for i in 0..count {
        let at = i as f32 / count as f32;
        phase = (phase + TAU * (from + (to - from) * at) / RATE as f32) % TAU;
        let fade = (at * 8.0).min((1.0 - at) * 2.0).min(1.0);
        out.extend(((phase.sin() * fade * LOUDNESS * f32::from(i16::MAX)) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_is_a_quiet_wave_file() {
        let wave = wave(520.0, 780.0);
        assert_eq!((&wave[..4], &wave[36..40]), (&b"RIFF"[..], &b"data"[..]));
        let samples: Vec<_> = wave[44..].as_chunks::<2>().0.iter().map(|bytes| i16::from_le_bytes(*bytes)).collect();
        assert_eq!(samples.len(), 2640);
        let most = samples.iter().map(|sample| sample.unsigned_abs()).max().unwrap();
        assert!((2000..5000).contains(&most), "{most}");
        assert!(samples[0].abs() < 200 && samples.last().unwrap().abs() < 200);
    }
}
