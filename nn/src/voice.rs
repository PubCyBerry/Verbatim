//! CAM++. 말한 사람마다 가까운 곳에 모이는 벡터로 목소리를 바꾼다.
//!
//! 구조는 3D-Speaker(Apache-2.0)의 것을 옮겼다. 파일은 `tools/voice/convert.py`로 만들고, 배치 정규화는 앞의 합성곱에 합쳐져 있다.
//! 값은 `[프레임][주파수][channel]`로 놓고, 주파수를 모두 섞은 뒤에는 주파수가 하나다.

use crate::{
    Result,
    audio::{Edges, Fbank, fbank::BINS},
    decoder::grow,
    gguf::{Gguf, Kind},
    kernels::{Pool, Shared, vec},
    tiny::linear::{Linear, Scratch},
};

/// `tools/voice/convert.py`로 만든 가중치. 앱에 넣어 내려받지 않아도 쓴다.
pub const WEIGHTS: &[u8] = include_bytes!("../assets/campplus-f16.gguf");

/// 벡터의 길이.
pub const WIDTH: usize = 192;

/// 주파수를 보존하는 앞단의 channel의 수.
const FRONT: usize = 32;
/// 합성곱 층이 이어 붙이는 channel의 수와, 그 층 안의 channel의 수.
const GROWTH: usize = 32;
const INNER: usize = 128;
/// 묶음마다 층의 수와, 합성곱이 읽는 프레임의 간격.
const BLOCKS: [(usize, usize); 3] = [(12, 1), (24, 2), (16, 2)];
/// 주변의 평균을 내는 프레임의 수.
const AROUND: usize = 100;
/// 한 번에 모아 곱하는 출력의 수.
const PIECE: usize = 256;

/// 계산의 입력과 출력. 한 자리의 값은 `step`개씩 떨어져 있고 앞의 `channels`개만 쓴다.
struct Image {
    values: Vec<f32>,
    frames: usize,
    bands: usize,
    step: usize,
}

/// 값을 옮기고 늘린 뒤 음수를 0으로 만든다.
struct Norm {
    scale: Vec<f32>,
    shift: Vec<f32>,
}

/// 합성곱. 한쪽으로 읽는 수는 홀수이고 밖은 0으로 본다.
struct Conv {
    linear: Linear,
    /// 곱하기 전에 입력에 하는 정규화.
    norm: Option<Norm>,
    inputs: usize,
    reach: Reach,
}

/// 합성곱이 읽는 자리.
#[derive(Clone, Copy)]
struct Reach {
    /// 읽는 프레임의 수와 간격, 출력마다 옮기는 프레임의 수.
    times: usize,
    spread: usize,
    hop: usize,
    /// 읽는 주파수의 수와, 출력마다 옮기는 주파수의 수.
    bands: usize,
    band_hop: usize,
}

const POINT: Reach = Reach { times: 1, spread: 1, hop: 1, bands: 1, band_hop: 1 };
const SQUARE: Reach = Reach { times: 3, bands: 3, ..POINT };

#[derive(Default)]
struct Buffers {
    taken: Vec<f32>,
    scratch: Scratch,
}

struct Residual {
    first: Conv,
    second: Conv,
    shortcut: Option<Conv>,
}

/// 앞의 출력을 모두 받아 [`GROWTH`]개를 더 내는 층.
struct Dense {
    narrow: Conv,
    local: Conv,
    /// 주변의 평균에서 channel마다의 비율을 구하는 두 층.
    context: Conv,
    gate: Conv,
}

struct Block {
    layers: Vec<Dense>,
    out: Conv,
}

/// 목소리를 벡터로 바꾸는 모델.
pub struct Voice {
    fbank: Fbank,
    first: Conv,
    residuals: Vec<Residual>,
    last: Conv,
    mix: Conv,
    blocks: Vec<Block>,
    norm: Norm,
    out: Conv,
    buffers: Buffers,
}

impl Image {
    fn new(values: Vec<f32>, frames: usize, bands: usize) -> Self {
        let step = values.len() / (frames * bands);
        Self { values, frames, bands, step }
    }

    fn relu(mut self) -> Self {
        self.values.iter_mut().for_each(|x| *x = x.max(0.0));
        self
    }
}

impl Norm {
    fn load(gguf: &Gguf, name: &str, width: usize) -> Result<Self> {
        let floats = |part: &str| Ok::<_, crate::Error>(gguf.floats(&format!("{name}.{part}"), &[width])?.to_vec());
        Ok(Self { scale: floats("scale")?, shift: floats("shift")? })
    }

    fn apply(&self, x: &mut [f32]) {
        for ((x, scale), shift) in x.iter_mut().zip(&self.scale).zip(&self.shift) {
            *x = (*x * scale + shift).max(0.0);
        }
    }
}

impl Conv {
    fn load(gguf: &Gguf, pool: &mut Pool, name: &str, [inputs, rows]: [usize; 2], reach: Reach) -> Result<Self> {
        let (weight, bias) = (format!("{name}.weight"), format!("{name}.bias"));
        let cols = reach.times * reach.bands * inputs;
        let linear = match gguf.tensor(&weight)?.kind {
            Kind::F32 | Kind::F16 => {
                let (table, mut values) = (gguf.table(&weight, &[cols, rows])?, vec![0.0; cols * rows]);
                values.chunks_exact_mut(cols).enumerate().for_each(|(row, values)| table.row(row, values));
                Linear::of_floats(values, rows, cols)
            }
            _ => Linear::of_matrix(gguf.matrix(pool, cols, &[(rows, weight)])?, Vec::new()),
        };
        let bias = if gguf.tensor(&bias).is_ok() { gguf.floats(&bias, &[rows])?.to_vec() } else { Vec::new() };
        Ok(Self { linear: linear.with_bias(bias), norm: None, inputs, reach })
    }

    fn after(self, norm: Norm) -> Self {
        Self { norm: Some(norm), ..self }
    }

    fn run(&self, pool: &mut Pool, b: &mut Buffers, x: &Image) -> Image {
        let Reach { times, spread, hop, bands, band_hop } = self.reach;
        let (frames, out_bands) = ((x.frames - 1) / hop + 1, (x.bands - 1) / band_hop + 1);
        let (count, rows, cols) = (frames * out_bands, self.linear.rows, self.linear.cols);
        let mut out = vec![0.0; count * rows];
        grow(&mut b.taken, PIECE.min(count) * cols);
        b.scratch.fit(&self.linear, PIECE.min(count));
        let (taken, shared, scratch) = (Shared::new(&mut b.taken), Shared::new(&mut out), b.scratch.share());
        // 출력의 자리 `at`이 읽는 값을 모은다.
        let take = |at: usize, to: &mut [f32]| {
            let (frame, band) = (at / out_bands * hop, at % out_bands * band_hop);
            for (tap, to) in to.chunks_exact_mut(self.inputs).enumerate() {
                let time = (frame + tap / bands * spread).checked_sub(times / 2 * spread).filter(|at| *at < x.frames);
                let from = (band + tap % bands).checked_sub(bands / 2).filter(|at| *at < x.bands);
                match time.zip(from) {
                    Some((time, from)) => {
                        to.copy_from_slice(&x.values[(time * x.bands + from) * x.step..][..self.inputs]);
                    }
                    None => to.fill(0.0),
                }
                if let Some(norm) = &self.norm {
                    norm.apply(to);
                }
            }
        };
        pool.run(&|worker| {
            for start in (0..count).step_by(PIECE) {
                let n = PIECE.min(count - start);
                for row in worker.chunks(n, 8).flatten() {
                    // SAFETY: 조각마다 다른 행에 쓴다.
                    take(start + row, unsafe { taken.get_mut(row * cols..(row + 1) * cols) });
                }
                worker.barrier();
                // SAFETY: 배열은 모두 이 함수에서만 쓰고, 위의 일은 barrier에서 끝났다.
                unsafe {
                    self.linear.run(worker, taken, n, shared.part(start * rows..(start + n) * rows), scratch);
                }
            }
        });
        Image::new(out, frames, out_bands)
    }
}

impl Residual {
    fn run(&self, pool: &mut Pool, b: &mut Buffers, x: Image) -> Image {
        let hidden = self.first.run(pool, b, &x).relu();
        let mut out = self.second.run(pool, b, &hidden);
        let x = self.shortcut.as_ref().map(|conv| conv.run(pool, b, &x)).unwrap_or(x);
        vec::add(&x.values, &mut out.values);
        out.relu()
    }
}

impl Dense {
    fn run(&self, pool: &mut Pool, b: &mut Buffers, x: &Image) -> Image {
        let x = self.narrow.run(pool, b, x).relu();
        let mut out = self.local.run(pool, b, &x);
        let mean = |values: &[f32]| {
            let mut sum = vec![0.0; INNER];
            values.as_chunks::<INNER>().0.iter().for_each(|row| vec::add(row, &mut sum));
            let count = (values.len() / INNER) as f32;
            sum.iter_mut().for_each(|sum| *sum /= count);
            sum
        };
        let whole = mean(&x.values);
        let around: Vec<f32> = x
            .values
            .chunks(AROUND * INNER)
            .flat_map(|part| {
                let mut part = mean(part);
                vec::add(&whole, &mut part);
                part
            })
            .collect();
        let count = around.len() / INNER;
        let context = self.context.run(pool, b, &Image::new(around, count, 1)).relu();
        let mut gate = self.gate.run(pool, b, &context).values;
        vec::sigmoid(&mut gate);
        for (out, gate) in out.values.chunks_mut(AROUND * GROWTH).zip(gate.as_chunks::<GROWTH>().0) {
            for row in out.as_chunks_mut::<GROWTH>().0 {
                row.iter_mut().zip(gate).for_each(|(x, gate)| *x *= gate);
            }
        }
        out
    }
}

impl Block {
    fn run(&self, pool: &mut Pool, b: &mut Buffers, x: &Image) -> Image {
        let width = x.step + GROWTH * self.layers.len();
        let mut all = Image::new(vec![0.0; x.frames * width], x.frames, 1);
        let put = |all: &mut Image, from: usize, x: &Image| {
            for (row, x) in all.values.chunks_exact_mut(width).zip(x.values.chunks_exact(x.step)) {
                row[from..from + x.len()].copy_from_slice(x);
            }
        };
        put(&mut all, 0, x);
        for (index, layer) in self.layers.iter().enumerate() {
            let more = layer.run(pool, b, &all);
            put(&mut all, x.step + GROWTH * index, &more);
        }
        self.out.run(pool, b, &all)
    }
}

impl Voice {
    pub fn load(gguf: &Gguf, pool: &mut Pool) -> Result<Self> {
        if gguf.text("general.architecture")? != "campplus" {
            return Err("not a speaker model".into());
        }
        let mut conv = |name: &str, sizes: [usize; 2], reach: Reach| Conv::load(gguf, pool, name, sizes, reach);
        let halved = Reach { band_hop: 2, ..SQUARE };
        let first = conv("first", [1, FRONT], SQUARE)?;
        let residuals = (0..4).map(|index| {
            let name = |part: &str| format!("residual.{index}.{part}");
            // 둘에 한 번 주파수를 반으로 줄인다.
            let reach = if index % 2 == 0 { halved } else { SQUARE };
            let shortcut = Reach { band_hop: 2, ..POINT };
            Ok(Residual {
                first: conv(&name("first"), [FRONT; 2], reach)?,
                second: conv(&name("second"), [FRONT; 2], SQUARE)?,
                shortcut: (index % 2 == 0).then(|| conv(&name("shortcut"), [FRONT; 2], shortcut)).transpose()?,
            })
        });
        let residuals = residuals.collect::<Result<_>>()?;
        let last = conv("last", [FRONT; 2], halved)?;
        let mix = conv("mix", [BINS / 8 * FRONT, INNER], Reach { times: 5, hop: 2, ..POINT })?;
        let (mut blocks, mut width) = (Vec::new(), INNER);
        for (at, (count, spread)) in BLOCKS.into_iter().enumerate() {
            let mut layers = Vec::new();
            for index in 0..count {
                let name = |part: &str| format!("block.{at}.{index}.{part}");
                layers.push(Dense {
                    narrow: conv(&name("narrow"), [width, INNER], POINT)?.after(Norm::load(
                        gguf,
                        &name("norm"),
                        width,
                    )?),
                    local: conv(&name("local"), [INNER, GROWTH], Reach { times: 3, spread, ..POINT })?,
                    context: conv(&name("context"), [INNER, INNER / 2], POINT)?,
                    gate: conv(&name("gate"), [INNER / 2, GROWTH], POINT)?,
                });
                width += GROWTH;
            }
            let name = |part: &str| format!("block.{at}.{part}");
            let out = conv(&name("out"), [width, width / 2], POINT)?.after(Norm::load(gguf, &name("norm"), width)?);
            blocks.push(Block { layers, out });
            width /= 2;
        }
        Ok(Self {
            fbank: Fbank::new(8_000.0, Edges::Cut),
            first,
            residuals,
            last,
            mix,
            blocks,
            norm: Norm::load(gguf, "norm", width)?,
            out: conv("out", [2 * width, WIDTH], POINT)?,
            buffers: Buffers::default(),
        })
    }

    /// 한 사람이 말한 16 kHz 음성을 길이가 1인 벡터로 바꾼다. 같은 사람의 벡터끼리는 곱의 합이 크다. 0.05초보다 짧으면 `None`이다.
    pub fn of(&mut self, pool: &mut Pool, pcm: &[f32]) -> Option<[f32; WIDTH]> {
        let mut mel = self.fbank.compute(pcm);
        let frames = mel.len() / BINS;
        // 표준편차를 내려면 줄인 뒤에도 프레임이 둘은 있어야 한다.
        if frames < 3 {
            return None;
        }
        let mut mean = [0.0; BINS];
        mel.as_chunks::<BINS>().0.iter().for_each(|row| vec::add(row, &mut mean));
        for row in mel.as_chunks_mut::<BINS>().0 {
            row.iter_mut().zip(&mean).for_each(|(x, sum)| *x -= sum / frames as f32);
        }
        let b = &mut self.buffers;
        let mut x = self.first.run(pool, b, &Image::new(mel, frames, BINS)).relu();
        for residual in &self.residuals {
            x = residual.run(pool, b, x);
        }
        x = self.last.run(pool, b, &x).relu();
        // 주파수와 channel을 이어 한 행으로 본다.
        x = self.mix.run(pool, b, &Image::new(x.values, x.frames, 1)).relu();
        for block in &self.blocks {
            x = block.run(pool, b, &x);
        }
        x.values.chunks_exact_mut(x.step).for_each(|row| self.norm.apply(row));
        let x = self.out.run(pool, b, &Image::new(spread(&x), 1, 1)).values;
        let length = vec::dot(&x, &x).sqrt().max(f32::MIN_POSITIVE);
        x.iter().map(|x| x / length).collect::<Vec<_>>().try_into().ok()
    }
}

/// channel마다의 평균과, 이어서 표준편차.
fn spread(x: &Image) -> Vec<f32> {
    let count = x.frames as f32;
    let (mut mean, mut square) = (vec![0.0; x.step], vec![0.0; x.step]);
    x.values.chunks_exact(x.step).for_each(|row| vec::add(row, &mut mean));
    mean.iter_mut().for_each(|sum| *sum /= count);
    for row in x.values.chunks_exact(x.step) {
        square.iter_mut().zip(row).zip(&mean).for_each(|((sum, x), mean)| *sum += (x - mean) * (x - mean));
    }
    mean.extend(square.into_iter().map(|sum: f32| (sum / (count - 1.0)).sqrt()));
    mean
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_convolution_reads_around_each_place() {
        // channel이 둘인 7 x 5의 값을 하나씩 곱해 더한 것과 견준다.
        let x = Image::new((0..70).map(|i| ((i * 37) % 23) as f32 - 11.0).collect(), 7, 5);
        for reach in
            [Reach { spread: 2, ..SQUARE }, Reach { hop: 2, band_hop: 2, ..SQUARE }, Reach { times: 5, ..POINT }]
        {
            let cols = reach.times * reach.bands * 2;
            let weights: Vec<f32> = (0..3 * cols).map(|i| ((i * 29) % 17) as f32 - 8.0).collect();
            let linear = Linear::of_floats(weights.clone(), 3, cols).with_bias(vec![1.0, 2.0, 3.0]);
            let conv = Conv { linear, norm: None, inputs: 2, reach };
            let out = conv.run(&mut Pool::new(2), &mut Buffers::default(), &x);
            let at = |time: isize, band: isize, channel: usize| match (0..7).contains(&time) && (0..5).contains(&band) {
                true => x.values[(time as usize * 5 + band as usize) * 2 + channel],
                false => 0.0,
            };
            let mut expected = Vec::new();
            for time in (0..7).step_by(reach.hop) {
                for band in (0..5).step_by(reach.band_hop) {
                    for row in 0..3 {
                        let taps = (0..cols).map(|i| {
                            let (tap, channel) = (i / 2, i % 2);
                            let time = time + (tap / reach.bands) as isize * reach.spread as isize
                                - (reach.times / 2 * reach.spread) as isize;
                            let band = band + (tap % reach.bands) as isize - (reach.bands / 2) as isize;
                            weights[row * cols + i] * at(time, band, channel)
                        });
                        expected.push(taps.sum::<f32>() + row as f32 + 1.0);
                    }
                }
            }
            assert_eq!(out.values, expected);
        }
    }

    #[test]
    fn the_spread_is_of_a_sample() {
        let x = Image::new(vec![1.0, 5.0, 3.0, 5.0, 5.0, 5.0], 3, 1);
        assert_eq!(spread(&x), [3.0, 5.0, 2.0, 0.0]);
    }
}
