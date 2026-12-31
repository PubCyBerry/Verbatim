//! Kaldi 방식의 log-mel. 25 ms의 창을 10 ms마다 옮기고, 음성의 앞뒤는 뒤집어 채운다.

use crate::audio::{
    fft::{Complex, RealFft},
    simd::{F32x4, LANES},
};

pub const BINS: usize = 80;
const WINDOW: usize = 400;
const HOP: usize = 160;
const FFT: usize = 512;
const RATE: f64 = 16_000.0;
const LOWEST: f64 = 20.0;
const HIGHEST: f64 = 7_600.0;
const PRE_EMPHASIS: f32 = 0.97;

struct Filter {
    first: usize,
    weights: Vec<f32>,
}

pub struct Fbank {
    /// FFT의 입력에 맞춰 1/2을 곱한 창.
    window: Vec<f32>,
    filters: Vec<Filter>,
    fft: RealFft<F32x4>,
    power: Vec<F32x4>,
}

impl Default for Fbank {
    fn default() -> Self {
        let mel = |hz: f64| 1127.0 * (1.0 + hz / 700.0).ln();
        let (low, high) = (mel(LOWEST), mel(HIGHEST));
        let step = (high - low) / (BINS + 1) as f64;
        let filter = |band: usize| {
            let [left, middle, right] = [0, 1, 2].map(|i| low + (band + i) as f64 * step);
            let weights: Vec<(usize, f32)> = (0..FFT / 2)
                .map(|bin| (bin, mel(bin as f64 * RATE / FFT as f64)))
                .filter(|(_, at)| *at > left && *at < right)
                .map(|(bin, at)| {
                    let weight =
                        if at <= middle { (at - left) / (middle - left) } else { (right - at) / (right - middle) };
                    (bin, weight as f32)
                })
                .collect();
            Filter {
                first: weights.first().map_or(0, |(bin, _)| *bin),
                weights: weights.into_iter().map(|(_, weight)| weight).collect(),
            }
        };
        let hann = |i: usize| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (WINDOW - 1) as f64).cos();
        Self {
            window: (0..WINDOW).map(|i| (hann(i).powf(0.85) / 2.0) as f32).collect(),
            filters: (0..BINS).map(filter).collect(),
            fft: RealFft::new(FFT),
            power: vec![F32x4::ZERO; FFT / 2 + 1],
        }
    }
}

impl Fbank {
    pub fn frames(samples: usize) -> usize {
        (samples + HOP / 2) / HOP
    }

    /// `[프레임][BINS]`
    pub fn compute(&mut self, pcm: &[f32]) -> Vec<f32> {
        let count = Self::frames(pcm.len());
        let mut out = vec![0.0; count * BINS];
        for (group, out) in out.chunks_mut(LANES * BINS).enumerate() {
            let mut lanes = [[0f32; WINDOW]; LANES];
            for (lane, samples) in lanes.iter_mut().take(out.len() / BINS).enumerate() {
                read(pcm, group * LANES + lane, samples);
                samples.iter_mut().zip(&self.window).for_each(|(x, window)| *x *= window);
            }
            let at = |i: usize| match i < WINDOW {
                true => F32x4::load(&[0, 1, 2, 3].map(|lane| lanes[lane][i])),
                false => F32x4::ZERO,
            };
            for (i, to) in self.fft.input().iter_mut().enumerate() {
                *to = Complex { re: at(2 * i), im: at(2 * i + 1) };
            }
            self.fft.power(&mut self.power);
            for (band, filter) in self.filters.iter().enumerate() {
                let power = &self.power[filter.first..];
                let energy = filter
                    .weights
                    .iter()
                    .zip(power)
                    .fold(F32x4::ZERO, |sum, (weight, power)| sum.plus(F32x4::splat(*weight), *power));
                let mut values = [0.0; LANES];
                energy.max(F32x4::splat(f32::EPSILON)).ln().store(&mut values);
                out.as_chunks_mut::<BINS>().0.iter_mut().zip(values).for_each(|(row, value)| row[band] = value);
            }
        }
        out
    }
}

/// `frame`번째 창의 샘플에서 평균을 빼고 앞 샘플의 일부를 뺀다.
fn read(pcm: &[f32], frame: usize, out: &mut [f32; WINDOW]) {
    let len = pcm.len() as isize;
    let start = (frame * HOP + HOP / 2) as isize - (WINDOW / 2) as isize;
    if start >= 0 && start + WINDOW as isize <= len {
        out.copy_from_slice(&pcm[start as usize..][..WINDOW]);
    } else {
        for (at, out) in (start..).zip(&mut *out) {
            let mut at = at;
            while at < 0 || at >= len {
                at = if at < 0 { -at - 1 } else { 2 * len - 1 - at };
            }
            *out = pcm[at as usize];
        }
    }
    let mean = out.iter().sum::<f32>() / WINDOW as f32;
    out.iter_mut().for_each(|x| *x -= mean);
    for i in (1..WINDOW).rev() {
        out[i] -= PRE_EMPHASIS * out[i - 1];
    }
    out[0] -= PRE_EMPHASIS * out[0];
}
