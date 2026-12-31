//! 음성 파일에서 푼 소리.

use std::{fmt, time::Duration};

use verbatim_core::{
    audio::{Resampler, SAMPLE_RATE, mix},
    say,
};

/// 푼 길이가 파일에 적힌 길이보다 이만큼 넘게 짧으면 끝까지 풀지 못한 것으로 본다. 부호기가 앞뒤에 붙인 무음 때문에 조금은 다를 수 있다.
const SHORT: Duration = Duration::from_secs(2);

/// 음성 파일을 앞에서부터 풀어 16 kHz mono를 내는 입력.
pub trait SoundSource: Send {
    /// 파일에 적힌 길이. 적혀 있지 않으면 `None`이고, 어림한 값일 수 있다. 다 푼 뒤의 길이는 받은 샘플 수로 센다.
    fn length_ms(&self) -> Option<u64>;

    /// 다음 소리를 `out`의 뒤에 붙인다. 한 번에 1초쯤이고, 한 샘플도 붙이지 않고 `More`일 수 있다. 나아가지 않는 파일에서는 10초까지
    /// 기다린다. 끝난 뒤에 다시 부르면 같은 답을 준다.
    fn read(&mut self, out: &mut Vec<f32>) -> Step;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    More,
    Done(Ended),
}

/// 파일을 푸는 일이 끝난 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// 끝까지 풀었다.
    Whole,
    /// 도중에 멈췄다. 그때까지의 소리는 쓸 수 있다.
    Cut,
    /// 끊긴 것인지 알 수 없다. 길이가 적혀 있지 않거나, 어림한 길이보다 짧다.
    Unsure,
}

/// 음성 파일을 열지 못한 까닭. 첫 소리를 풀지 못한 것도 여기에 든다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundError {
    /// 음성 파일이 아니거나 모르는 형식이다.
    NotSound,
    /// 소리가 들어 있지 않다.
    NoTrack,
    /// 이 형식을 풀 수 없다.
    NoDecoder(String),
    /// 첫 소리부터 풀리지 않는다.
    Broken,
    Io(String),
}

impl fmt::Display for SoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSound => f.write_str(say::app::not_sound()),
            Self::NoTrack => f.write_str(say::app::no_track()),
            Self::NoDecoder(kind) => f.write_str(&say::app::no_decoder(kind)),
            Self::Broken => f.write_str(say::app::broken_file()),
            Self::Io(e) => f.write_str(&say::app::unread_file(e)),
        }
    }
}

/// 이어지는 소리를 16 kHz mono로 바꾸고 길이를 센다.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Default)]
pub struct Mono {
    /// 지금 들어오는 소리의 속도와 채널 수.
    shape: Option<(u32, usize)>,
    resampler: Option<Resampler>,
    mixed: Vec<f32>,
    /// 지금까지 낸 샘플의 수.
    pub samples: u64,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl Mono {
    /// 앞으로 들어올 소리의 속도와 채널 수를 정한다. 도중에 달라지면 앞의 소리를 마무리하고 이어 간다. 쓸 수 없는 값이면 false.
    pub fn set_shape(&mut self, rate: u32, channels: usize, out: &mut Vec<f32>) -> bool {
        if !(4_000..=768_000).contains(&rate) || !(1..=32).contains(&channels) {
            return false;
        }
        if self.shape != Some((rate, channels)) {
            let Some(resampler) = Resampler::new(rate) else { return false };
            self.finish(out);
            self.shape = Some((rate, channels));
            self.resampler = Some(resampler);
        }
        true
    }

    /// 아직 모양을 정하지 않았는지 여부.
    pub fn is_unset(&self) -> bool {
        self.shape.is_none()
    }

    /// 채널이 번갈아 든 소리를 바꿔 `out`의 뒤에 붙인다. 모양을 아직 정하지 않았으면 false.
    pub fn feed(&mut self, pcm: &[f32], out: &mut Vec<f32>) -> bool {
        let (Some((_, channels)), Some(resampler)) = (self.shape, &mut self.resampler) else { return false };
        let before = out.len();
        self.mixed.clear();
        mix(pcm, channels, &mut self.mixed);
        resampler.feed(&self.mixed, out);
        self.samples += (out.len() - before) as u64;
        true
    }

    /// 소리가 끝났다. 남은 것을 `out`의 뒤에 붙인다.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let before = out.len();
        if let Some(resampler) = self.resampler.take() {
            resampler.finish(out);
        }
        self.shape = None;
        self.samples += (out.len() - before) as u64;
    }
}

/// 오류 없이 끝난 파일을 끝까지 풀었는지 여부. Android의 추출기는 읽다가 난 오류도 파일의 끝으로 알리므로 길이를 견줘야 안다.
///
/// `told`는 파일에 적힌 길이이고, `estimated`는 그것이 어림한 값인지 여부다. 뒤가 잘린 ogg에는 길이가 없다.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn ending(samples: u64, told: Option<Duration>, estimated: bool) -> Ended {
    let heard = Duration::from_micros(samples * 1_000_000 / SAMPLE_RATE as u64);
    match told {
        Some(told) if heard + SHORT < told && estimated => Ended::Unsure,
        Some(told) if heard + SHORT < told => Ended::Cut,
        Some(_) => Ended::Whole,
        None => Ended::Unsure,
    }
}

/// 바이트로 온 소리를 -1과 1 사이의 수로 바꾼다. `encoding`은 Android의 `AudioFormat.ENCODING_PCM_*`이다. 모르는 값이면 false.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn to_floats(bytes: &[u8], encoding: i32, out: &mut Vec<f32>) -> bool {
    let whole = |sample: [u8; 4]| i32::from_le_bytes(sample) as f32 / 2_147_483_648.0;
    // 망가진 값이 필터에 들어가면 그 뒤의 소리까지 망가진다.
    let float = |sample: [u8; 4]| Some(f32::from_le_bytes(sample)).filter(|x| x.is_finite()).unwrap_or(0.0);
    match encoding {
        2 => out.extend(bytes.as_chunks().0.iter().map(|&b| f32::from(i16::from_le_bytes(b)) / 32_768.0)),
        3 => out.extend(bytes.iter().map(|&b| (f32::from(b) - 128.0) / 128.0)),
        4 => out.extend(bytes.as_chunks().0.iter().map(|&b| float(b))),
        21 => out.extend(bytes.as_chunks().0.iter().map(|&[a, b, c]| whole([0, a, b, c]))),
        22 => out.extend(bytes.as_chunks().0.iter().map(|&b| whole(b))),
        _ => return false,
    }
    true
}

/// 파일을 모두 풀어 소리와 끝난 까닭을 돌려준다. 짧은 파일에만 쓴다. `give_up`이 참이 되면 거기까지만 푼다.
pub fn read_all(source: &mut dyn SoundSource, give_up: impl Fn() -> bool) -> (Vec<f32>, Ended) {
    let mut pcm = Vec::new();
    loop {
        if let Step::Done(ended) = source.read(&mut pcm) {
            return (pcm, ended);
        }
        if give_up() {
            return (pcm, Ended::Cut);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_ends_early_is_not_whole() {
        let after = |seconds: u64, told: Option<u64>, estimated| {
            ending(seconds * SAMPLE_RATE as u64, told.map(Duration::from_secs), estimated)
        };
        assert_eq!(after(60, Some(60), false), Ended::Whole);
        assert_eq!(after(58, Some(60), false), Ended::Whole);
        assert_eq!(after(57, Some(60), false), Ended::Cut);
        assert_eq!(after(57, Some(60), true), Ended::Unsure);
        assert_eq!(after(90, Some(60), false), Ended::Whole);
        assert_eq!(after(57, None, false), Ended::Unsure);
    }

    #[test]
    fn a_change_of_shape_keeps_all_of_the_sound() {
        let (mut mono, mut out) = (Mono::default(), Vec::new());
        assert!(!mono.feed(&[0.5; 4], &mut out));
        assert!(mono.set_shape(48_000, 2, &mut out) && mono.feed(&[0.5; 48_000], &mut out));
        // 같은 모양을 다시 알려도 이어진다.
        assert!(mono.set_shape(48_000, 2, &mut out) && mono.feed(&[0.5; 48_000], &mut out));
        assert!(mono.set_shape(44_100, 1, &mut out) && mono.feed(&[0.5; 44_100], &mut out));
        mono.finish(&mut out);
        assert_eq!((out.len(), mono.samples), (2 * SAMPLE_RATE, 2 * SAMPLE_RATE as u64));
        // 이어 붙인 두 조각의 사이에서 소리가 끊기지 않는다.
        assert!((out[SAMPLE_RATE / 2] - 0.5).abs() < 1e-5);
        for (rate, channels) in [(0, 1), (48_000, 0), (767_999, 1)] {
            assert!(!mono.set_shape(rate, channels, &mut out), "{rate} Hz, {channels} channels");
        }
    }

    #[test]
    fn every_encoding_gives_the_same_sound() {
        let floats = |bytes: &[u8], encoding| {
            let mut out = Vec::new();
            to_floats(bytes, encoding, &mut out).then_some(out)
        };
        let half = Some(vec![0.5, -1.0]);
        assert_eq!(floats(&[0, 0x40, 0, 0x80], 2), half);
        assert_eq!(floats(&[192, 0], 3), half);
        assert_eq!(floats(&[0.5f32.to_le_bytes(), (-1f32).to_le_bytes()].concat(), 4), half);
        assert_eq!(floats(&[0, 0, 0x40, 0, 0, 0x80], 21), half);
        assert_eq!(floats(&[0, 0, 0, 0x40, 0, 0, 0, 0x80], 22), half);
        assert_eq!(floats(&f32::NAN.to_le_bytes(), 4), Some(vec![0.0]));
        assert_eq!(floats(&[0; 4], 99), None);
    }
}
