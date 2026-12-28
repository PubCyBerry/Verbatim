//! 음성 인식 모델의 입력인 log-mel spectrogram.
//!
//! 중간 결과는 구간의 처음부터 다시 전사하지만, 앞에서 구한 프레임은 음성이 뒤에 더 붙어도 바뀌지 않는다. [`Mel`]은 정규화하기
//! 전의 프레임과 정규화에 쓰는 통계를 남겨 두고, 새로 들어온 음성의 프레임만 계산한다.

use super::{
    fft::{Complex, RealFft},
    simd::{F32x4, LANES, transpose},
};
use crate::{Result, gguf::Gguf};

/// 음성의 앞뒤에 덧붙이는 샘플.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pad {
    Zero,
    /// 끝 샘플을 기준으로 뒤집은 음성.
    Reflect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Normalize {
    /// 자연로그. mel마다 평균을 0, 표준편차를 1로 맞춘다(Cohere Transcribe 2).
    PerFeature,
    /// 상용로그. 가장 큰 값보다 8 넘게 작은 값을 자르고 `(x + 4) / 4`로 옮긴다(Whisper, Qwen3-ASR).
    PerUtterance,
    /// 자연로그를 그대로 쓴다(Nemotron 3 Diarization).
    None,
}

#[derive(Clone, Debug)]
pub struct MelConfig {
    pub n_fft: usize,
    pub hop: usize,
    pub n_mels: usize,
    /// 앞 샘플에 곱해 빼는 값.
    pub pre_emphasis: f32,
    pub pad: Pad,
    pub normalize: Normalize,
    /// 창. 길이는 4의 배수이고 `n_fft`를 넘지 않는다.
    pub window: Vec<f32>,
    /// `[n_mels][n_fft / 2 + 1]`
    pub filterbank: Vec<f32>,
}

impl MelConfig {
    /// 음성 인식 모델과 화자 구분 모델의 설정.
    pub fn read(gguf: &Gguf) -> Result<Self> {
        let key = |name: &str| format!("stt.frontend.{name}");
        let size = |name: &str| gguf.size(&key(name));
        let (n_fft, n_mels) = (size("n_fft")?, size("num_mels")?);
        let normalize = match gguf.text(&key("normalize"))? {
            "per_feature" => Normalize::PerFeature,
            "per_utterance" | "whisper_logmel" => Normalize::PerUtterance,
            "none" => Normalize::None,
            other => return Err(format!("unsupported mel normalization: {other}").into()),
        };
        Ok(Self {
            n_fft,
            hop: size("hop_length")?,
            n_mels,
            pre_emphasis: gguf.f32(&key("pre_emphasis"))?,
            // Nemotron 3 Diarization의 파일에는 이 값이 없다.
            pad: if gguf.text(&key("pad_mode")).is_ok_and(|mode| mode == "reflect") { Pad::Reflect } else { Pad::Zero },
            normalize,
            window: gguf.floats("frontend.window", &[size("win_length")?])?.to_vec(),
            filterbank: gguf.floats("frontend.mel_filterbank", &[n_fft / 2 + 1, n_mels])?.to_vec(),
        })
    }
}

/// `[프레임][n_mels]`를 `[n_mels][프레임]`으로 바꾼다.
pub fn by_mel(frames: &[f32], n_mels: usize, out: &mut Vec<f32>) {
    let count = frames.len() / n_mels;
    out.clear();
    out.resize(frames.len(), 0.0);
    // 캐시에 담기는 크기로 나누어 옮긴다.
    const BLOCK: usize = 16;
    for (b, block) in frames.chunks(BLOCK * n_mels).enumerate() {
        for (m, row) in out.chunks_exact_mut(count).enumerate() {
            let row = &mut row[b * BLOCK..];
            row.iter_mut().zip(block.iter().skip(m).step_by(n_mels)).for_each(|(to, &x)| *to = x);
        }
    }
}

/// 2^-24. 자연로그를 구하기 전에 더한다.
const LOG_GUARD: f32 = 5.960_464_5e-8;
/// 상용로그를 구하기 전의 최솟값.
const LOG_FLOOR: f32 = 1e-10;
const STD_GUARD: f64 = 1e-5;

/// 소리가 없을 때의 자연로그. log-mel은 이 값보다 작아지지 않는다.
fn lowest() -> f64 {
    f64::from(LOG_GUARD).ln()
}

/// mel 하나를 만드는 주파수의 범위와 가중치의 위치.
#[derive(Clone)]
struct Filter {
    bin: usize,
    weights: std::ops::Range<usize>,
}

/// 구간 하나의 log-mel을 계산한다. 구간이 바뀌면 [`reset`](Self::reset)을 부른다.
#[derive(Clone)]
pub struct Mel {
    hop: usize,
    n_mels: usize,
    pre_emphasis: f32,
    pad: Pad,
    normalize: Normalize,
    /// FFT의 입력에 맞춰 1/2을 곱한 창.
    window: Vec<f32>,
    filters: Vec<Filter>,
    weights: Vec<F32x4>,
    fft: RealFft<F32x4>,
    power: Vec<F32x4>,
    /// 모자라는 샘플을 채운 창 네 개.
    edge: Vec<f32>,
    block: Vec<f32>,

    /// 뒤에 음성이 더 붙어도 바뀌지 않는 프레임의 log-mel. `[프레임][n_mels]`
    done: Vec<f32>,
    stats: Stats,
}

/// 프레임들의 통계.
#[derive(Clone)]
struct Stats {
    /// mel마다 [`lowest`]와의 차이를 더한 것과 그 제곱을 더한 것. [`Normalize::PerFeature`]만 쓴다.
    ///
    /// 침묵에 가까우면 모든 값이 가장 작은 값에 몰린다. 그 값을 빼지 않고 더하면 분산을 구할 때 유효 숫자가 사라진다.
    sums: Vec<[f64; 2]>,
    max: f32,
}

impl Stats {
    fn new(n_mels: usize) -> Self {
        Self { sums: vec![[0.0; 2]; n_mels], max: f32::NEG_INFINITY }
    }

    fn add(&mut self, frames: &[f32], normalize: Normalize) {
        match normalize {
            Normalize::PerFeature => {
                let lowest = lowest();
                for frame in frames.chunks_exact(self.sums.len()) {
                    for ([sum, squares], &x) in self.sums.iter_mut().zip(frame) {
                        let x = f64::from(x) - lowest;
                        *sum += x;
                        *squares += x * x;
                    }
                }
            }
            Normalize::PerUtterance => {
                let (frames, rest) = frames.as_chunks::<LANES>();
                let max = frames.iter().fold(F32x4::splat(self.max), |max, x| max.max(F32x4::load(x)));
                self.max = rest.iter().copied().fold(max.highest(), f32::max);
            }
            Normalize::None => {}
        }
    }
}

impl Mel {
    pub fn new(config: MelConfig) -> Result<Self> {
        let MelConfig { n_fft, hop, n_mels, pre_emphasis, pad, normalize, window, filterbank } = config;
        let bins = n_fft / 2 + 1;
        if window.is_empty() || !window.len().is_multiple_of(4) || window.len() > n_fft || hop == 0 {
            return Err(format!("unsupported window of {} samples", window.len()).into());
        }
        if n_mels == 0 || !n_mels.is_multiple_of(LANES) || filterbank.len() != n_mels * bins {
            return Err(format!("unsupported mel filter bank of {} values", filterbank.len()).into());
        }
        let mut weights = Vec::new();
        let filters = filterbank
            .chunks_exact(bins)
            .map(|row| {
                let from = row.iter().position(|&w| w != 0.0).unwrap_or(0);
                let to = row.iter().rposition(|&w| w != 0.0).map_or(from, |k| k + 1);
                let start = weights.len();
                weights.extend(row[from..to].iter().map(|&w| F32x4::splat(w)));
                Filter { bin: from, weights: start..weights.len() }
            })
            .collect();
        Ok(Self {
            hop,
            n_mels,
            pre_emphasis,
            pad,
            normalize,
            edge: vec![0.0; LANES * window.len()],
            window: window.into_iter().map(|w| w / 2.0).collect(),
            filters,
            weights,
            fft: RealFft::new(n_fft),
            power: vec![F32x4::ZERO; bins],
            block: vec![0.0; LANES * n_mels],
            done: Vec::new(),
            stats: Stats::new(n_mels),
        })
    }

    pub fn n_mels(&self) -> usize {
        self.n_mels
    }

    /// 앞서 계산한 프레임을 버린다.
    pub fn reset(&mut self) {
        self.done.clear();
        self.stats = Stats::new(self.n_mels);
    }

    /// 구간의 처음부터 지금까지의 음성 `pcm`의 log-mel을 `out`에 `[프레임][n_mels]`로 적고 프레임 수를 돌려준다.
    ///
    /// [`reset`](Self::reset)을 부른 뒤로 같은 구간의 음성을 넣어야 한다. 앞서 넣은 것보다 짧아도 된다. `length`가 `pcm`보다
    /// 길면 뒤를 0으로 채운 음성으로 본다. 프레임 수는 `length / hop`이다.
    pub fn compute(&mut self, pcm: &[f32], length: usize, out: &mut Vec<f32>) -> Result<usize> {
        let half = self.window.len() / 2;
        let length = length.max(pcm.len());
        let frames = length / self.hop;
        if frames < 2 || (self.pad == Pad::Reflect && length <= half) {
            return Err(format!("the audio is too short: {length} samples").into());
        }
        // t번째 창은 t * hop - half부터 t * hop + half 앞까지다. 뒤집어 붙이는 앞부분은 half번째 샘플까지 쓴다.
        let settled = pcm.len().saturating_sub(half).div_ceil(self.hop).min(frames);
        let voiced = (pcm.len() + half).div_ceil(self.hop).min(frames);

        if self.done.len() > settled * self.n_mels {
            self.done.truncate(settled * self.n_mels);
            self.stats = Stats::new(self.n_mels);
            self.stats.add(&self.done, self.normalize);
        }

        let known = self.done.len() / self.n_mels;
        out.clear();
        out.reserve(frames * self.n_mels);
        out.extend_from_slice(&self.done);
        for first in (known..voiced).step_by(LANES) {
            self.log_mel(pcm, length, first);
            let count = LANES.min(voiced - first);
            out.extend_from_slice(&self.block[..count * self.n_mels]);
        }
        let silence = match self.normalize {
            Normalize::PerUtterance => LOG_FLOOR.log10(),
            _ => lowest() as f32,
        };
        out.resize(frames * self.n_mels, silence);

        let fresh = &out[known * self.n_mels..settled * self.n_mels];
        self.done.extend_from_slice(fresh);
        self.stats.add(fresh, self.normalize);
        let mut stats = self.stats.clone();
        stats.add(&out[settled * self.n_mels..], self.normalize);
        self.normalize(&stats, frames, out);
        Ok(frames)
    }

    /// `first`부터 네 프레임의 log-mel을 `block`에 적는다.
    fn log_mel(&mut self, pcm: &[f32], length: usize, first: usize) {
        let len = self.window.len();
        let half = len / 2;
        let start = (first * self.hop).checked_sub(half + 1);
        let end = (first + LANES - 1) * self.hop + half;
        let (window, _) = self.window.as_chunks::<4>();
        let (to, _) = self.fft.input().as_chunks_mut::<2>();
        let used = window.len();
        let mut fill = |lanes: [&[f32]; LANES], before: Option<[&[f32]; LANES]>| {
            let alpha = F32x4::splat(self.pre_emphasis);
            let lanes = lanes.map(|x| &x.as_chunks::<4>().0[..used]);
            let before = before.map(|x| x.map(|x| &x.as_chunks::<4>().0[..used]));
            for (i, (to, window)) in to.iter_mut().zip(window).enumerate() {
                let window = F32x4::load(window);
                let rows: [F32x4; LANES] = std::array::from_fn(|t| {
                    let x = F32x4::load(&lanes[t][i]);
                    before.map_or(x, |before| x.minus(alpha, F32x4::load(&before[t][i]))).mul(window)
                });
                let [a, b, c, d] = transpose(rows);
                *to = [Complex { re: a, im: b }, Complex { re: c, im: d }];
            }
            to[used..].fill([Complex::default(); 2]);
        };
        match start {
            Some(start) if end <= pcm.len() => {
                let at = |t: usize| start + t * self.hop;
                let lanes = [0, 1, 2, 3].map(|t| &pcm[at(t) + 1..][..len]);
                let before = [0, 1, 2, 3].map(|t| &pcm[at(t)..][..len]);
                fill(lanes, (self.pre_emphasis != 0.0).then_some(before));
            }
            _ => {
                let sample = |at: isize| sample(pcm, length, self.pad, self.pre_emphasis, at);
                for (t, lane) in self.edge.chunks_exact_mut(len).enumerate() {
                    let from = ((first + t) * self.hop) as isize - half as isize;
                    lane.iter_mut().zip(from..).for_each(|(to, at)| *to = sample(at));
                }
                fill([0, 1, 2, 3].map(|t| &self.edge[t * len..][..len]), None);
            }
        }
        self.fft.power(&mut self.power);

        let (guard, floor, scale) = match self.normalize {
            Normalize::PerUtterance => (0.0, LOG_FLOOR, std::f32::consts::LOG10_E),
            _ => (LOG_GUARD, 0.0, 1.0),
        };
        let [guard, floor, scale] = [guard, floor, scale].map(F32x4::splat);
        for (m, filters) in self.filters.as_chunks::<LANES>().0.iter().enumerate() {
            let rows = transpose(std::array::from_fn(|i| {
                let weights = &self.weights[filters[i].weights.clone()];
                let power = &self.power[filters[i].bin..][..weights.len()];
                let sum = weights.iter().zip(power).fold(guard, |sum, (&w, &x)| sum.plus(w, x));
                sum.max(floor).ln().mul(scale)
            }));
            for (t, row) in rows.into_iter().enumerate() {
                let (to, _) = self.block[t * self.n_mels + m * LANES..].as_chunks_mut::<LANES>();
                row.store(&mut to[0]);
            }
        }
    }

    fn normalize(&self, stats: &Stats, frames: usize, out: &mut [f32]) {
        match self.normalize {
            Normalize::PerFeature => {
                let count = frames as f64;
                let mut scale = vec![[0.0f32; 2]; self.n_mels];
                for (scale, [sum, squares]) in scale.iter_mut().zip(&stats.sums) {
                    let mean = sum / count;
                    let variance = ((squares - sum * mean) / (count - 1.0)).max(0.0);
                    *scale = [(mean + lowest()) as f32, (1.0 / (variance.sqrt() + STD_GUARD)) as f32];
                }
                for frame in out.chunks_exact_mut(self.n_mels) {
                    frame.iter_mut().zip(&scale).for_each(|(x, [mean, inverse])| *x = (*x - mean) * inverse);
                }
            }
            Normalize::PerUtterance => {
                let floor = stats.max - 8.0;
                out.iter_mut().for_each(|x| *x = (x.max(floor) + 4.0) * 0.25);
            }
            Normalize::None => {}
        }
    }
}

/// 덧붙인 샘플까지 센 위치 `at`의 샘플.
fn sample(pcm: &[f32], length: usize, pad: Pad, pre_emphasis: f32, at: isize) -> f32 {
    let length = length as isize;
    let at = match pad {
        Pad::Zero if !(0..length).contains(&at) => return 0.0,
        Pad::Zero => at,
        Pad::Reflect if at >= length => 2 * length - 2 - at,
        Pad::Reflect => at.abs(),
    };
    let get = |at: isize| usize::try_from(at).ok().and_then(|at| pcm.get(at)).copied().unwrap_or(0.0);
    // 창 전체가 음성 안에 있을 때와 같은 명령으로 계산한다. 반올림이 다르면 같은 프레임의 값이 구간의 길이에 따라 달라진다.
    let mut lanes = [0.0; LANES];
    F32x4::splat(get(at)).minus(F32x4::splat(pre_emphasis), F32x4::splat(get(at - 1))).store(&mut lanes);
    lanes[0]
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    const HOP: usize = 160;
    const N_MELS: usize = 8;

    fn config(normalize: Normalize) -> MelConfig {
        let (n_fft, pre_emphasis, pad) = match normalize {
            Normalize::PerUtterance => (400, 0.0, Pad::Reflect),
            _ => (512, 0.97, Pad::Zero),
        };
        let bins = n_fft / 2 + 1;
        let triangle = |m: usize, k: usize| (1.0 - (k as f32 / 20.0 - m as f32 - 1.0).abs()).max(0.0) * 0.02;
        MelConfig {
            n_fft,
            hop: HOP,
            n_mels: N_MELS,
            pre_emphasis,
            pad,
            normalize,
            window: (0..400).map(|i| (0.5 - 0.5 * (2.0 * PI * f64::from(i) / 400.0).cos()) as f32).collect(),
            filterbank: (0..N_MELS).flat_map(|m| (0..bins).map(move |k| triangle(m, k))).collect(),
        }
    }

    /// 음의 높이와 크기가 바뀌는 소리에 잡음을 섞은 음성.
    fn voice(len: usize) -> Vec<f32> {
        let mut noise = 1u32;
        let mut sample = |i: usize| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (t, noise) = (i as f64 / 16_000.0, f64::from(noise) / f64::from(u32::MAX) - 0.5);
            let loudness = (t * 5.0).sin().abs() * 0.4;
            (loudness * (2.0 * PI * (200.0 + 300.0 * t) * t).sin() + 0.02 * noise) as f32
        };
        (0..len).map(&mut sample).collect()
    }

    /// 정의대로 배정밀도로 계산한 log-mel.
    fn direct(c: &MelConfig, pcm: &[f32], length: usize) -> Vec<f64> {
        let (n, half) = (length as isize, c.window.len() as isize / 2);
        let get = |i: isize| usize::try_from(i).ok().and_then(|i| pcm.get(i)).map_or(0.0, |&x| f64::from(x));
        let emphasized = |i: isize| get(i) - f64::from(c.pre_emphasis) * get(i - 1);
        let sample = |i: isize| match c.pad {
            Pad::Zero => {
                if (0..n).contains(&i) {
                    emphasized(i)
                } else {
                    0.0
                }
            }
            Pad::Reflect => emphasized(if i < 0 {
                -i
            } else if i >= n {
                2 * n - 2 - i
            } else {
                i
            }),
        };
        let mut out = Vec::new();
        for t in 0..length / c.hop {
            let from = (t * c.hop) as isize - half;
            let x: Vec<f64> = c.window.iter().zip(from..).map(|(&w, i)| f64::from(w) * sample(i)).collect();
            let power = |k: usize| {
                let angle = |i: usize| 2.0 * PI * ((i * k) % c.n_fft) as f64 / c.n_fft as f64;
                let part = |f: fn(f64) -> f64| x.iter().enumerate().map(|(i, x)| x * f(angle(i))).sum::<f64>();
                part(f64::cos).powi(2) + part(f64::sin).powi(2)
            };
            let power: Vec<f64> = (0..=c.n_fft / 2).map(power).collect();
            for filter in c.filterbank.chunks_exact(power.len()) {
                let sum: f64 = filter.iter().zip(&power).map(|(&w, p)| f64::from(w) * p).sum();
                out.push(match c.normalize {
                    Normalize::PerUtterance => sum.max(1e-10).log10(),
                    _ => (sum + 2f64.powi(-24)).ln(),
                });
            }
        }
        match c.normalize {
            Normalize::PerFeature => {
                for m in 0..c.n_mels {
                    let row: Vec<f64> = out.iter().skip(m).step_by(c.n_mels).copied().collect();
                    let mean = row.iter().sum::<f64>() / row.len() as f64;
                    let variance = row.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (row.len() - 1) as f64;
                    let scaled = |x: f64| (x - mean) / (variance.sqrt() + 1e-5);
                    out.iter_mut().skip(m).step_by(c.n_mels).for_each(|x| *x = scaled(*x));
                }
            }
            Normalize::PerUtterance => {
                let max = out.iter().copied().fold(f64::MIN, f64::max);
                out.iter_mut().for_each(|x| *x = (x.max(max - 8.0) + 4.0) / 4.0);
            }
            Normalize::None => {}
        }
        out
    }

    const ALL: [Normalize; 3] = [Normalize::PerFeature, Normalize::PerUtterance, Normalize::None];

    #[test]
    fn values_match_the_definition() {
        for normalize in ALL {
            let mut mel = Mel::new(config(normalize)).unwrap();
            for (samples, length) in [(3333, 3333), (4800, 4800), (3210, 6400), (6390, 6400)] {
                let (pcm, mut out) = (voice(samples), Vec::new());
                mel.reset();
                assert_eq!(mel.compute(&pcm, length, &mut out).unwrap(), length / HOP);
                let exact = direct(&config(normalize), &pcm, length);
                assert_eq!(out.len(), exact.len());
                for (i, (a, b)) in out.iter().zip(exact).enumerate() {
                    assert!((f64::from(*a) - b).abs() < 1e-4, "{normalize:?}, {samples}, {i}: {a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_growing_segment_gives_the_same_values_as_a_new_one() {
        let pcm = voice(20_000);
        for normalize in ALL {
            let (mut growing, mut new) = (Mel::new(config(normalize)).unwrap(), Mel::new(config(normalize)).unwrap());
            let (mut a, mut b) = (Vec::new(), Vec::new());
            // 구간이 닫히면 끝의 침묵이 빠져 앞서 넣은 것보다 짧아질 수 있다.
            for end in [500, 520, 3000, 3001, 9600, 20_000, 15_111] {
                growing.compute(&pcm[..end], end, &mut a).unwrap();
                new.reset();
                new.compute(&pcm[..end], end, &mut b).unwrap();
                assert!(a == b, "{normalize:?}, {end}");
            }
        }
    }

    #[test]
    fn silence_has_no_features() {
        let (mut mel, mut out) = (Mel::new(config(Normalize::PerFeature)).unwrap(), Vec::new());
        mel.compute(&[0.0; 16_000], 0, &mut out).unwrap();
        assert!(out.iter().all(|x| x.abs() < 1e-3));
        assert!(mel.compute(&[0.0; 319], 0, &mut out).is_err());
    }

    #[test]
    fn rows_become_columns() {
        let frames: Vec<f32> = (0..35 * 4).map(|i| i as f32).collect();
        let mut out = Vec::new();
        by_mel(&frames, 4, &mut out);
        assert!((0..35).all(|t| (0..4).all(|m| out[m * 35 + t] == frames[t * 4 + m])));
    }
}
