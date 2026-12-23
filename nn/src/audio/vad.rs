//! Silero VAD v6.2. 16 kHz 음성 512 샘플(32 ms)마다 말소리일 확률을 낸다.
//!
//! 앞 프레임의 끝 64 샘플, 프레임 512 샘플, 끝을 뒤집어 붙인 64 샘플을 이어 놓고 길이 256의 창 네 개로 나눈다. 창마다 구한
//! 스펙트럼의 크기를 convolution 네 층과 LSTM 한 층에 차례로 넣는다.

use super::{
    fft::{Complex, RealFft},
    simd::{F32x4, LANES, transpose},
};
use crate::Result;

/// `examples/pack_vad.rs`가 GGUF 파일에서 만든 가중치. f32 값을 [`Vad::new`]가 읽는 순서로 늘어놓고, 값마다 첫째 바이트를
/// 모두 적은 뒤 둘째, 셋째, 넷째 바이트를 적었다. 비슷한 바이트가 모여 있어 APK에서 더 작게 압축된다.
const WEIGHTS: &[u8] = include_bytes!("../../assets/silero-vad-v6.2.bin");

/// 프레임 하나의 샘플 수.
pub const FRAME: usize = 512;

const CONTEXT: usize = 64;
const N_FFT: usize = 256;
const HOP: usize = 128;
const BINS: usize = N_FFT / 2 + 1;
const HIDDEN: usize = 128;
const GATES: usize = 4 * HIDDEN;

/// 출력을 레지스터 `R`개에 담기는 만큼씩 묶은 가중치. 묶음마다 입력 순서로 이어져 있어 메모리를 차례로 읽는다.
///
/// 덧셈의 결과가 나올 때까지 다른 덧셈을 하려면 누적값이 레지스터 열여섯 개쯤 되어야 한다. 그래서 한꺼번에 계산하는 줄이
/// 적은 행렬일수록 `R`을 크게 잡는다.
struct Weights<const R: usize> {
    inputs: usize,
    rows: Vec<[F32x4; R]>,
}

impl<const R: usize> Weights<R> {
    const PANEL: usize = R * LANES;

    /// `at`은 출력과 입력의 번호로 가중치를 찾는다.
    fn new(inputs: usize, outputs: usize, at: impl Fn(usize, usize) -> f32) -> Self {
        assert!(outputs.is_multiple_of(Self::PANEL));
        let row = |panel: usize, input: usize| -> [F32x4; R] {
            let output = panel * Self::PANEL;
            std::array::from_fn(|r| F32x4::load(&std::array::from_fn(|l| at(output + r * LANES + l, input))))
        };
        let places = (0..outputs / Self::PANEL).flat_map(|p| (0..inputs).map(move |i| (p, i)));
        Self { inputs, rows: places.map(|(p, i)| row(p, i)).collect() }
    }

    /// `y[t] += W x[t]`. `y`에는 출력이 `T`줄 이어져 있다. 여러 줄을 함께 계산하면 가중치를 한 번만 읽는다.
    fn add_rows<const T: usize>(&self, x: [&[f32]; T], y: &mut [f32]) {
        let outputs = self.rows.len() / self.inputs * Self::PANEL;
        let x = x.map(|x| &x[..self.inputs]);
        for (panel, rows) in self.rows.chunks_exact(self.inputs).enumerate() {
            let mut sums = [[F32x4::ZERO; R]; T];
            for (i, row) in rows.iter().enumerate() {
                for (sums, x) in sums.iter_mut().zip(x) {
                    let x = F32x4::splat(x[i]);
                    sums.iter_mut().zip(row).for_each(|(sum, &w)| *sum = sum.plus(w, x));
                }
            }
            for (t, sums) in sums.iter().enumerate() {
                let (to, _) = y[t * outputs + panel * Self::PANEL..][..Self::PANEL].as_chunks_mut::<LANES>();
                to.iter_mut().zip(sums).for_each(|(to, sum)| F32x4::load(to).add(*sum).store(to));
            }
        }
    }

    fn add(&self, x: &[f32], y: &mut [f32]) {
        self.add_rows([x], y);
    }
}

/// kernel의 길이가 3이고 양쪽을 0으로 한 칸씩 채우는 convolution과 ReLU.
struct Conv<const R: usize> {
    inputs: usize,
    stride: usize,
    /// kernel의 자리마다 나눈 가중치.
    taps: [Weights<R>; 3],
    bias: Vec<f32>,
}

impl<const R: usize> Conv<R> {
    fn new(stored: &mut Stored, inputs: usize, outputs: usize, stride: usize) -> Self {
        let weight = stored.take(3 * inputs * outputs);
        let bias = stored.take(outputs);
        let taps = [0, 1, 2].map(|k| Weights::new(inputs, bias.len(), |o, i| weight[(o * inputs + i) * 3 + k]));
        Self { inputs, stride, taps, bias }
    }

    /// `x`는 `[steps][inputs]`, `y`는 `[steps.div_ceil(stride)][outputs]`. `steps`는 4 이하여야 한다.
    fn run(&self, x: &[f32], y: &mut [f32]) {
        let outputs = self.bias.len();
        let steps = x.len() / self.inputs;
        y.chunks_exact_mut(outputs).for_each(|y| y.copy_from_slice(&self.bias));
        for (k, tap) in self.taps.iter().enumerate() {
            // 첫 출력의 첫 입력은 채워 넣은 0이다.
            let first = usize::from(k == 0);
            let input = |to: usize| to * self.stride + k - 1;
            let count = (first..y.len() / outputs).take_while(|&to| input(to) < steps).count();
            let row = |t: usize| &x[input(first + t) * self.inputs..][..self.inputs];
            let y = &mut y[first * outputs..];
            match count {
                0 => {}
                1 => tap.add(row(0), y),
                2 => tap.add_rows([row(0), row(1)], y),
                3 => tap.add_rows([row(0), row(1), row(2)], y),
                _ => tap.add_rows([row(0), row(1), row(2), row(3)], y),
            }
        }
        let (y, _) = y.as_chunks_mut::<4>();
        y.iter_mut().for_each(|y| F32x4::load(y).max(F32x4::ZERO).store(y));
    }
}

/// 앱에 넣은 가중치를 앞에서부터 읽는다.
struct Stored {
    at: usize,
}

impl Stored {
    fn take(&mut self, count: usize) -> Vec<f32> {
        let planes = WEIGHTS.len() / 4;
        let value = |i| f32::from_le_bytes([0, 1, 2, 3].map(|byte| WEIGHTS[byte * planes + i]));
        let values = (self.at..self.at + count).map(value).collect();
        self.at += count;
        values
    }
}

pub struct Vad {
    window: Vec<f32>,
    fft: RealFft<F32x4>,
    conv0: Conv<4>,
    conv1: Conv<8>,
    conv2: Conv<16>,
    conv3: Conv<16>,
    input: Weights<16>,
    recurrent: Weights<16>,
    gate_bias: Vec<f32>,
    head: Vec<f32>,
    head_bias: f32,

    hidden: [f32; HIDDEN],
    cell: [f32; HIDDEN],
    context: [f32; CONTEXT],
    /// 아직 한 프레임이 되지 않은 샘플.
    pending: Vec<f32>,

    power: Vec<F32x4>,
    /// encoder의 입력과 층마다의 출력.
    layers: [Vec<f32>; 5],
    gates: Vec<f32>,
}

impl Vad {
    #[expect(clippy::new_without_default, reason = "가중치를 읽는 일이라 기본값이 아니다")]
    pub fn new() -> Self {
        let mut stored = Stored { at: 0 };
        let window = stored.take(N_FFT).iter().map(|w| w / 2.0).collect();
        let conv0 = Conv::new(&mut stored, BINS, 128, 1);
        let conv1 = Conv::new(&mut stored, 128, 64, 2);
        let conv2 = Conv::new(&mut stored, 64, 64, 2);
        let conv3 = Conv::new(&mut stored, 64, HIDDEN, 1);
        let [input, recurrent] = [(); 2].map(|()| {
            let weight = stored.take(HIDDEN * GATES);
            Weights::new(HIDDEN, GATES, |o, i| weight[o * HIDDEN + i])
        });
        let [bias, other] = [(); 2].map(|()| stored.take(GATES));
        let vad = Self {
            window,
            fft: RealFft::new(N_FFT),
            conv0,
            conv1,
            conv2,
            conv3,
            input,
            recurrent,
            gate_bias: bias.iter().zip(other).map(|(a, b)| a + b).collect(),
            head: stored.take(HIDDEN),
            head_bias: stored.take(1)[0],
            hidden: [0.0; HIDDEN],
            cell: [0.0; HIDDEN],
            context: [0.0; CONTEXT],
            pending: Vec::with_capacity(FRAME),
            power: vec![F32x4::ZERO; BINS],
            layers: [4 * BINS, 4 * 128, 2 * 64, 64, HIDDEN].map(|len| vec![0.0; len]),
            gates: vec![0.0; GATES],
        };
        debug_assert_eq!(4 * stored.at, WEIGHTS.len());
        vad
    }

    /// 앞서 넣은 음성을 잊는다.
    pub fn reset(&mut self) {
        self.hidden.fill(0.0);
        self.cell.fill(0.0);
        self.context.fill(0.0);
        self.pending.clear();
    }

    /// 음성을 임의의 크기로 넣으면 완성된 프레임의 확률을 차례로 `out`에 넘긴다. 남은 샘플은 다음 호출과 이어진다.
    pub fn feed(&mut self, mut pcm: &[f32], mut out: impl FnMut(f32)) -> Result<()> {
        // 유한하지 않은 값이 한 번 들어가면 LSTM의 상태에 남아 그 뒤의 확률이 모두 NaN이 된다.
        if !pcm.iter().all(|x| x.is_finite()) {
            return Err("the audio has a value that is not finite".into());
        }
        if !self.pending.is_empty() {
            let (head, rest) = pcm.split_at(pcm.len().min(FRAME - self.pending.len()));
            self.pending.extend_from_slice(head);
            pcm = rest;
            let Ok(frame) = <[f32; FRAME]>::try_from(&self.pending[..]) else { return Ok(()) };
            self.pending.clear();
            out(self.frame(&frame));
        }
        let (frames, rest) = pcm.as_chunks::<FRAME>();
        frames.iter().for_each(|frame| out(self.frame(frame)));
        self.pending.extend_from_slice(rest);
        Ok(())
    }

    fn frame(&mut self, frame: &[f32; FRAME]) -> f32 {
        self.spectrum(frame);
        let [spectrum, a, b, c, d] = &mut self.layers;
        self.conv0.run(spectrum, a);
        self.conv1.run(a, b);
        self.conv2.run(b, c);
        self.conv3.run(c, d);
        self.gates.copy_from_slice(&self.gate_bias);
        self.input.add(&self.layers[4], &mut self.gates);
        self.recurrent.add(&self.hidden, &mut self.gates);
        self.step()
    }

    /// 창 네 개의 스펙트럼 크기를 `layers[0]`에 `[창][주파수]`로 적는다.
    fn spectrum(&mut self, frame: &[f32; FRAME]) {
        let mut padded = [0.0; CONTEXT + FRAME + CONTEXT];
        padded[..CONTEXT].copy_from_slice(&self.context);
        padded[CONTEXT..][..FRAME].copy_from_slice(frame);
        for i in 0..CONTEXT {
            padded[CONTEXT + FRAME + i] = frame[FRAME - 2 - i];
        }
        self.context.copy_from_slice(&frame[FRAME - CONTEXT..]);

        let (padded, _) = padded.as_chunks::<4>();
        let (window, _) = self.window.as_chunks::<4>();
        let (to, _) = self.fft.input().as_chunks_mut::<2>();
        for (i, (to, window)) in to.iter_mut().zip(window).enumerate() {
            let window = F32x4::load(window);
            let [a, b, c, d] = transpose([0, 1, 2, 3].map(|t| F32x4::load(&padded[t * HOP / 4 + i]).mul(window)));
            *to = [Complex { re: a, im: b }, Complex { re: c, im: d }];
        }
        self.fft.power(&mut self.power);

        let (bins, last) = self.power.as_chunks::<4>();
        for (i, bins) in bins.iter().enumerate() {
            for (t, row) in transpose(bins.map(F32x4::sqrt)).into_iter().enumerate() {
                let (to, _) = self.layers[0][t * BINS + 4 * i..].as_chunks_mut::<4>();
                row.store(&mut to[0]);
            }
        }
        let mut nyquist = [0.0; 4];
        last[0].sqrt().store(&mut nyquist);
        nyquist.iter().enumerate().for_each(|(t, &x)| self.layers[0][t * BINS + BINS - 1] = x);
    }

    /// LSTM을 한 번 진행하고 확률을 구한다. `gates`에는 input, forget, cell, output 순서로 값이 있다.
    fn step(&mut self) -> f32 {
        let (gates, _) = self.gates.as_chunks::<4>();
        let part = |i: usize| &gates[i * HIDDEN / 4..][..HIDDEN / 4];
        let (input, forget, update, output) = (part(0), part(1), part(2), part(3));
        let (cell, _) = self.cell.as_chunks_mut::<4>();
        let (hidden, _) = self.hidden.as_chunks_mut::<4>();
        let (head, _) = self.head.as_chunks::<4>();
        let gate = |x: &[f32; 4]| F32x4::load(x).sigmoid();
        let mut logit = F32x4::ZERO;
        for j in 0..HIDDEN / 4 {
            let kept = gate(&forget[j]).mul(F32x4::load(&cell[j]));
            let c = kept.plus(gate(&input[j]), F32x4::load(&update[j]).tanh());
            let h = gate(&output[j]).mul(c.tanh());
            c.store(&mut cell[j]);
            h.store(&mut hidden[j]);
            logit = logit.plus(F32x4::load(&head[j]), h.max(F32x4::ZERO));
        }
        let mut prob = [0.0; 4];
        F32x4::splat(logit.sum() + self.head_bias).sigmoid().store(&mut prob);
        prob[0]
    }
}
