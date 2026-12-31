//! 행렬곱이 아닌 계산. 버퍼가 모자라면 GPU에 맡기지 않고 오류를 돌려준다.

use super::{Gpu, Shader};
use crate::Result;

/// `NONE`이면 bias를 더하지 않는다. `common.hlsli`와 같다.
const NONE: u32 = u32::MAX;
/// `attend.hlsl`이 한 번에 읽는 프레임 수의 한도.
pub const LONGEST: usize = 1024;

/// 정규화의 가중치와 bias처럼 작은 값을 모두 모아 둔 버퍼의 한 자리.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    at: u32,
    len: usize,
}

impl Place {
    /// 바로 뒤에 이어 놓은 값까지 합쳐 `len`개로 본 자리.
    pub fn widened(self, len: usize) -> Self {
        Self { len, ..self }
    }
}

/// 한 버퍼에 모을 값.
#[derive(Default)]
pub struct Floats(Vec<f32>);

impl Floats {
    pub fn add(&mut self, values: &[f32]) -> Place {
        let place = Place { at: self.0.len() as u32, len: values.len() };
        self.0.extend_from_slice(values);
        place
    }

    pub fn upload<G: Gpu>(&self, gpu: &mut G) -> Result<G::Buffer> {
        let buffer = gpu.buffer(self.0.len() * 4)?;
        write(gpu, &buffer, &self.0)?;
        Ok(buffer)
    }
}

pub fn write<G: Gpu>(gpu: &mut G, to: &G::Buffer, values: &[f32]) -> Result<()> {
    // SAFETY: f32의 배열을 바이트로 본다. 모든 비트 값이 올바르다.
    gpu.upload(to, 0, unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), size_of_val(values)) })
}

/// `at`번째 값부터 읽는다.
pub fn read<G: Gpu>(gpu: &mut G, from: &G::Buffer, at: usize, values: &mut [f32]) -> Result<()> {
    // SAFETY: 위와 같다.
    gpu.read(from, at * 4, unsafe { std::slice::from_raw_parts_mut(values.as_mut_ptr().cast(), size_of_val(values)) })
}

/// 모델 하나의 작은 값이 든 버퍼와 함께 부르는 계산들.
pub struct Ops<'a, G: Gpu> {
    pub gpu: &'a mut G,
    pub floats: &'a G::Buffer,
}

/// 3 × 3 convolution의 입력과 가중치.
#[derive(Clone, Copy)]
pub struct Image {
    pub frames: usize,
    pub bands: usize,
    pub channels: usize,
    /// `[3 x 3][channel]`
    pub weight: Place,
    pub bias: Place,
    /// 입력의 channel이 하나인지 여부.
    pub mono: bool,
    /// 결과에 silu를 구할지 여부.
    pub silu: bool,
}

/// 줄의 수와 폭.
#[derive(Clone, Copy)]
pub struct Size {
    pub rows: usize,
    pub width: usize,
}

/// head로 나눈 attention의 크기.
#[derive(Clone, Copy)]
pub struct Heads {
    pub count: usize,
    pub heads: usize,
    pub width: usize,
}

/// 줄마다 이어 붙인 값 가운데 `from`부터.
pub struct Columns<'a, G: Gpu> {
    pub data: &'a G::Buffer,
    pub stride: usize,
    pub from: usize,
}

/// head마다 줄 `room`개가 있는 배열. 버퍼의 `at`에서 시작하고, `first`번째 줄부터 쓴다.
#[derive(Clone, Copy)]
pub struct Rows {
    pub at: usize,
    pub room: usize,
    pub first: usize,
}

impl Rows {
    fn end(self, heads: usize, width: usize) -> usize {
        self.at + heads * self.room * width
    }
}

/// head로 나누면서 하는 일.
pub struct Turned<'a, G: Gpu> {
    /// 정규화의 가중치와 eps.
    pub norm: Option<(Place, f32)>,
    /// 회전의 표와 첫 줄의 위치.
    pub turns: Option<(&'a G::Buffer, usize)>,
}

/// attention이 읽는 것.
#[derive(Clone, Copy)]
pub struct Reads {
    /// key와 value가 시작하는 자리. `[head / share][room][width]`
    pub keys: usize,
    pub values: usize,
    pub room: usize,
    /// 읽는 줄의 수.
    pub length: usize,
    /// key 하나를 함께 쓰는 query head의 수.
    pub share: usize,
    /// 첫 query의 위치. 있으면 query는 자기 위치까지만 읽는다.
    pub position: Option<usize>,
}

impl<G: Gpu> Ops<'_, G> {
    /// 버퍼마다 f32가 이만큼 있는지 본다. shader는 네 개씩 읽으므로 폭은 4의 배수여야 한다.
    fn check(&self, width: usize, sizes: &[(&G::Buffer, usize)]) -> Result<()> {
        if !width.is_multiple_of(4) || sizes.iter().any(|(buffer, len)| self.gpu.len(buffer) < len * 4) {
            return Err("a calculation does not fit in its buffers".into());
        }
        Ok(())
    }

    fn placed(place: Place, len: usize) -> Result<u32> {
        if place.len == len { Ok(place.at) } else { Err("a weight has an unexpected size".into()) }
    }

    /// `out[rows][width]`에 정규화한 `x`를 쓴다.
    pub fn norm(&mut self, x: &G::Buffer, out: &G::Buffer, rows: usize, weight: Place, eps: f32) -> Result<()> {
        let width = weight.len;
        self.check(width, &[(x, rows * width), (out, rows * width)])?;
        let numbers = [width as u32, weight.at, eps.to_bits()];
        self.gpu.run(Shader::Norm, rows * width * 2, &numbers, &[x, self.floats], &[out], [rows as u32, 1])
    }

    /// `x[rows][2 * width]`에 bias를 더하고 두 절반을 합친 `out[rows][width]`를 쓴다.
    pub fn gate(
        &mut self,
        x: &G::Buffer,
        out: &G::Buffer,
        size: Size,
        bias: Option<Place>,
        swiglu: bool,
    ) -> Result<()> {
        let Size { rows, width } = size;
        self.check(width, &[(x, rows * 2 * width), (out, rows * width)])?;
        let bias = bias.map_or(Ok(NONE), |bias| Self::placed(bias, 2 * width))?;
        let numbers = [width as u32, bias, swiglu.into()];
        self.gpu.run(
            Shader::Gate,
            rows * width * 8,
            &numbers,
            &[x, self.floats],
            &[out],
            [width.div_ceil(256) as u32, rows as u32],
        )
    }

    /// `to += scale * (x + bias)`
    pub fn add(&mut self, x: &G::Buffer, to: &G::Buffer, size: Size, bias: Option<Place>, scale: f32) -> Result<()> {
        let bias = bias.map_or(Ok(NONE), |bias| Self::placed(bias, size.width))?;
        self.sum(x, to, [size.rows, size.width], [bias, scale.to_bits(), 1, 0])
    }

    /// `out = x + bias`, `silu`면 `out = silu(x + bias)`
    pub fn shift(&mut self, x: &G::Buffer, out: &G::Buffer, rows: usize, bias: Place, silu: bool) -> Result<()> {
        self.sum(x, out, [rows, bias.len], [bias.at, 1f32.to_bits(), 0, silu.into()])
    }

    pub fn copy(&mut self, x: &G::Buffer, out: &G::Buffer, rows: usize, width: usize) -> Result<()> {
        self.sum(x, out, [rows, width], [NONE, 1f32.to_bits(), 0, 0])
    }

    fn sum(&mut self, x: &G::Buffer, out: &G::Buffer, [rows, width]: [usize; 2], rest: [u32; 4]) -> Result<()> {
        self.check(width, &[(x, rows * width), (out, rows * width)])?;
        let [bias, scale, keep, silu] = rest;
        let numbers = [width as u32, bias, scale, keep, silu];
        self.gpu.run(
            Shader::Sum,
            rows * width * 4,
            &numbers,
            &[x, self.floats],
            &[out],
            [width.div_ceil(256) as u32, rows as u32],
        )
    }

    /// `x[count][stride]`의 `from`번째 값부터 이어진 head를 나눠 `out`의 `to`에 쓴다.
    ///
    /// `norm`이 있으면 정규화하고, `turns`(`[위치][width / 2]`의 (cos, sin))가 있으면 `position`부터의 위치만큼 회전한다.
    pub fn split(&mut self, x: Columns<G>, out: &G::Buffer, to: Rows, h: Heads, how: Turned<G>) -> Result<()> {
        let end = x.from + h.heads * h.width;
        let turns = how.turns.map(|(turns, position)| (turns, (position + h.count) * h.width));
        self.check(h.width / 2, &[(x.data, h.count * x.stride), (out, to.end(h.heads, h.width))])?;
        self.check(4, turns.as_slice())?;
        if h.width > 256 || end > x.stride || to.first + h.count > to.room {
            return Err("the attention is too large".into());
        }
        let (norm, eps) = match how.norm {
            Some((norm, eps)) => (Self::placed(norm, h.width)?, eps),
            None => (NONE, 0.0),
        };
        let position = how.turns.map_or(NONE, |(_, position)| position as u32);
        let [stride, from, width] = [x.stride, x.from, h.width].map(|size| size as u32);
        let [at, room, first] = [to.at, to.room, to.first].map(|size| size as u32);
        let numbers = [stride, from, width, norm, eps.to_bits(), position, at, room, first];
        let turns = how.turns.map_or(self.floats, |(turns, _)| turns);
        self.gpu.run(
            Shader::Heads,
            h.count * h.heads * h.width * 4,
            &numbers,
            &[x.data, self.floats, turns],
            &[out],
            [h.count as u32, h.heads as u32],
        )
    }

    /// `queries[head][count][width]`로 `state`의 key와 value를 읽어 `out[count][heads * width]`를 쓴다.
    pub fn attend(
        &mut self,
        queries: &G::Buffer,
        state: &G::Buffer,
        out: &G::Buffer,
        h: Heads,
        r: Reads,
    ) -> Result<()> {
        let all = h.count * h.heads * h.width;
        let rows = |at| Rows { at, room: r.room, first: 0 }.end(h.heads / r.share, h.width);
        self.check(h.width, &[(queries, all), (out, all), (state, rows(r.keys)), (state, rows(r.values))])?;
        if r.length > LONGEST.min(r.room) || h.width > 256 || !h.heads.is_multiple_of(r.share) {
            return Err("the attention is too large".into());
        }
        let [count, heads, width] = [h.count, h.heads, h.width].map(|size| size as u32);
        let [length, room, share, keys, values] = [r.length, r.room, r.share, r.keys, r.values].map(|x| x as u32);
        let scale = 1.0 / (h.width as f32).sqrt();
        let position = r.position.map_or(NONE, |position| position as u32);
        let numbers = [count, heads, width, scale.to_bits(), length, room, share, position, keys, values];
        self.gpu.run(
            Shader::Attend,
            2 * h.count.next_multiple_of(4) * h.heads * h.width * r.length,
            &numbers,
            &[queries, state],
            &[out],
            [count.div_ceil(4), heads],
        )
    }

    /// 채널마다 따로 하는 시간 방향 convolution. `out = silu(conv(x) + bias)`이고 크기는 모두 `[count][bias의 길이]`다.
    pub fn taps(&mut self, x: &G::Buffer, out: &G::Buffer, count: usize, taps: Place, bias: Place) -> Result<()> {
        let width = bias.len;
        self.check(width, &[(x, count * width), (out, count * width)])?;
        let numbers = [count as u32, width as u32, taps.at, bias.at, (taps.len / width) as u32];
        let groups = [width.div_ceil(256) as u32, count as u32];
        self.gpu.run(Shader::Taps, count * width * (taps.len / width), &numbers, &[x, self.floats], &[out], groups)
    }

    /// `[시간][주파수][channel]`인 `x`의 시간과 주파수를 반으로 줄인다.
    pub fn image(&mut self, x: &G::Buffer, out: &G::Buffer, i: Image) -> Result<()> {
        let (rows, row) = (i.frames.div_ceil(2), i.bands / 2 * i.channels);
        let input = i.frames * i.bands * if i.mono { 1 } else { i.channels };
        self.check(i.channels, &[(x, input), (out, rows * row)])?;
        let [weight, bias] = [Self::placed(i.weight, 9 * i.channels)?, Self::placed(i.bias, i.channels)?];
        let sizes = [i.frames, i.bands, i.channels].map(|size| size as u32);
        let numbers = [sizes[0], sizes[1], sizes[2], weight, bias, i.mono.into(), i.silu.into()];
        let groups = [row.div_ceil(256) as u32, rows as u32];
        self.gpu.run(Shader::Image, rows * row * 9, &numbers, &[x, self.floats], &[out], groups)
    }

    /// `[rows][bands][channels]`를 `[rows][channels][bands]`로 바꾼다.
    pub fn flip(&mut self, x: &G::Buffer, out: &G::Buffer, [rows, bands, channels]: [usize; 3]) -> Result<()> {
        let width = bands * channels;
        self.check(width, &[(x, rows * width), (out, rows * width)])?;
        let groups = [width.div_ceil(256) as u32, rows as u32];
        self.gpu.run(Shader::Flip, rows * width, &[bands as u32, channels as u32], &[x], &[out], groups)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{
        super::d3d12::{
            D3d12,
            tests::{complaints, device},
        },
        Columns, Floats, Heads, Image, Ops, Reads, Rows, Size, Turned, read, write,
    };
    use crate::{
        attention::{Rope, turn},
        gpu::Gpu,
        kernels::{Pool, Shared, depthwise_conv1d, vec},
    };

    /// 값이 고르게 흩어진, -2에서 2까지의 수.
    fn values(seed: usize, len: usize) -> Vec<f32> {
        let mix = |i: usize| (((i + 1) * (seed * 2 + 1)) as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40;
        (0..len).map(|i| mix(i) as f32 / (1 << 22) as f32 - 2.0).collect()
    }

    /// `input`을 올리고 `run`이 채운 버퍼를 `expected`와 비교한다. `old`는 결과를 쓸 버퍼에 있던 값이다.
    fn compare(
        floats: &Floats,
        input: &[f32],
        old: &[f32],
        expected: &[f32],
        run: impl FnOnce(&mut Ops<D3d12>, &<D3d12 as Gpu>::Buffer, &<D3d12 as Gpu>::Buffer),
    ) {
        let mut gpu = device();
        let floats = floats.upload(&mut gpu).unwrap();
        let (x, out) = (gpu.buffer(input.len() * 4).unwrap(), gpu.buffer(expected.len() * 4).unwrap());
        write(&mut gpu, &x, input).unwrap();
        write(&mut gpu, &out, old).unwrap();
        run(&mut Ops { gpu: &mut gpu, floats: &floats }, &x, &out);
        let mut got = vec![0.0; expected.len()];
        read(&mut gpu, &out, 0, &mut got).unwrap();
        let largest = expected.iter().fold(0f32, |most, value| most.max(value.abs()));
        assert!(largest > 0.0);
        for (i, (got, expected)) in got.iter().zip(expected).enumerate() {
            assert!((got - expected).abs() <= largest * 3e-6, "value {i}: {got}, expected {expected}");
        }
        assert_eq!(complaints(&gpu).unwrap_or_default(), Vec::<String>::new());
    }

    #[test]
    fn normalizes_and_gates_like_the_cpu() {
        let (rows, width) = (5, 296);
        let (x, weight, bias) = (values(1, rows * width), values(2, width), values(3, width));
        let mut floats = Floats::default();
        let (weight_at, bias_at) = (floats.add(&weight), floats.add(&bias));

        let mut expected = vec![0.0; rows * width];
        for (x, out) in x.chunks(width).zip(expected.chunks_mut(width)) {
            vec::rms_norm(x, &weight, 1e-5, out);
        }
        compare(&floats, &x, &[], &expected, |ops, x, out| ops.norm(x, out, rows, weight_at, 1e-5).unwrap());

        for swiglu in [true, false] {
            let half = width / 2;
            let expected: Vec<f32> = x
                .chunks(width)
                .flat_map(|row| {
                    let mut row = row.to_vec();
                    vec::add(&bias, &mut row);
                    let (a, b) = row.split_at_mut(half);
                    if swiglu {
                        vec::swiglu(a, b)
                    } else {
                        vec::glu(a, b)
                    }
                    a.to_vec()
                })
                .collect();
            compare(&floats, &x, &[], &expected, |ops, x, out| {
                let size = Size { rows, width: half };
                ops.gate(x, out, size, Some(bias_at), swiglu).unwrap();
            });
        }
    }

    #[test]
    fn adds_like_the_cpu() {
        let (rows, width) = (3, 260);
        let (x, old, bias) = (values(1, rows * width), values(4, rows * width), values(3, width));
        let mut floats = Floats::default();
        let bias_at = floats.add(&bias);
        let shifted: Vec<f32> = x.iter().zip(bias.iter().cycle()).map(|(x, bias)| x + bias).collect();
        let mut expected = old.clone();
        vec::axpy(0.5, &shifted, &mut expected);
        compare(&floats, &x, &old, &expected, |ops, x, out| {
            ops.add(x, out, Size { rows, width }, Some(bias_at), 0.5).unwrap();
        });
        compare(&floats, &x, &old, &shifted, |ops, x, out| ops.shift(x, out, rows, bias_at, false).unwrap());
        compare(&floats, &x, &old, &x, |ops, x, out| ops.copy(x, out, rows, width).unwrap());
        let mut expected = shifted;
        vec::silu(&mut expected);
        compare(&floats, &x, &old, &expected, |ops, x, out| ops.shift(x, out, rows, bias_at, true).unwrap());
    }

    #[test]
    fn splits_heads_like_the_cpu() {
        let (h, stride, from, eps) = (Heads { count: 7, heads: 3, width: 40 }, 200, 60, 1e-5);
        let (x, norm) = (values(5, h.count * stride), values(6, h.width));
        let mut floats = Floats::default();
        let norm_at = floats.add(&norm);
        let turns = Rope::new(10_000.0, h.width).turns(20);
        let flat: Vec<f32> = turns.iter().flat_map(|(cos, sin)| [*cos, *sin]).collect();
        // 앞서 읽은 줄 뒤에 쓴다. 다른 줄은 그대로 남는다.
        let (to, position) = (Rows { at: 80, room: 12, first: 4 }, 13);
        let old = values(9, to.end(h.heads, h.width));
        for (normalizes, turned) in [(true, true), (true, false), (false, false)] {
            let mut expected = old.clone();
            for head in 0..h.heads {
                for row in 0..h.count {
                    let out = &mut expected[to.at + (head * to.room + to.first + row) * h.width..][..h.width];
                    out.copy_from_slice(&x[row * stride + from + head * h.width..][..h.width]);
                    if normalizes {
                        let from = out.to_owned();
                        vec::rms_norm(&from, &norm, eps, out);
                    }
                    if turned {
                        turn(out, &turns[(position + row) * h.width / 2..][..h.width / 2]);
                    }
                }
            }
            compare(&floats, &x, &old, &expected, |ops, x, out| {
                let table = ops.gpu.buffer(flat.len() * 4).unwrap();
                write(ops.gpu, &table, &flat).unwrap();
                let how =
                    Turned { norm: normalizes.then_some((norm_at, eps)), turns: turned.then_some((&table, position)) };
                ops.split(Columns { data: x, stride, from }, out, to, h, how).unwrap();
            });
        }
    }

    #[test]
    fn attends_like_the_cpu() {
        // query 네 개가 한 묶음이므로 나누어떨어지지 않는 수로 한다.
        let h = Heads { count: 7, heads: 4, width: 40 };
        let (room, share) = (90, 2);
        let rows = h.heads / share * room * h.width;
        let (queries, state) = (values(5, h.count * h.heads * h.width), values(6, 2 * rows));
        for (length, position) in [(70, None), (77, Some(70)), (7, Some(0))] {
            let mut expected = vec![0.0; h.count * h.heads * h.width];
            for (at, out) in expected.chunks_mut(h.width).enumerate() {
                let (row, head) = (at / h.heads, at % h.heads);
                let length = position.map_or(length, |position| position + row + 1);
                let part = |from: usize| &state[from + head / share * room * h.width..][..length * h.width];
                let mut weights = vec![0.0; length];
                vec::dots(&queries[(head * h.count + row) * h.width..][..h.width], part(0), &mut weights);
                vec::softmax(&mut weights, 1.0 / (h.width as f32).sqrt());
                vec::weighted_sum(&weights, part(rows), out);
            }
            let reads = Reads { keys: 0, values: rows, room, length, share, position };
            compare(&Floats(vec![0.0]), &queries, &[], &expected, |ops, x, out| {
                let from = ops.gpu.buffer(state.len() * 4).unwrap();
                write(ops.gpu, &from, &state).unwrap();
                ops.attend(x, &from, out, h, reads).unwrap();
                assert!(ops.attend(x, &from, out, h, Reads { length: room + 1, ..reads }).is_err());
            });
        }
    }

    #[test]
    fn convolves_over_time_like_the_cpu() {
        let (count, width, length) = (11, 268, 9);
        let (x, taps, bias) = (values(1, count * width), values(2, length * width), values(3, width));
        let mut floats = Floats::default();
        let (taps_at, bias_at) = (floats.add(&taps), floats.add(&bias));
        let mut expected = vec![0.0; count * width];
        let out = Shared::new(&mut expected);
        // SAFETY: 배열은 이 함수에서만 쓴다.
        Pool::new(1).run(&|worker| unsafe {
            depthwise_conv1d(worker, Shared::read_only(&x), &taps, width, length / 2, out);
        });
        expected.chunks_mut(width).for_each(|row| vec::add(&bias, row));
        vec::silu(&mut expected);
        compare(&floats, &x, &[], &expected, |ops, x, out| ops.taps(x, out, count, taps_at, bias_at).unwrap());
    }

    #[test]
    fn halves_images_and_flips_them() {
        let (frames, bands, channels) = (7, 8, 72);
        let (weight, bias) = (values(2, 9 * channels), values(3, channels));
        let mut floats = Floats::default();
        let (weight_at, bias_at) = (floats.add(&weight), floats.add(&bias));
        for (mono, silu) in [(true, true), (false, false)] {
            let each = if mono { 1 } else { channels };
            let x = values(1, frames * bands * each);
            let mut expected = Vec::new();
            for at in 0..frames.div_ceil(2) * bands / 2 * channels {
                let (row, band, channel) = (at / channels / (bands / 2), at / channels % (bands / 2), at % channels);
                let taps = (0..9).filter_map(|tap| {
                    let from = (2 * row + tap / 3).checked_sub(1).filter(|&row| row < frames)?;
                    let column = (2 * band + tap % 3).checked_sub(1).filter(|&column| column < bands)?;
                    Some(x[(from * bands + column) * each + channel % each] * weight[tap * channels + channel])
                });
                expected.push(bias[channel] + taps.sum::<f32>());
            }
            if silu {
                vec::silu(&mut expected);
            }
            let image = Image { frames, bands, channels, weight: weight_at, bias: bias_at, mono, silu };
            compare(&floats, &x, &[], &expected, |ops, x, out| ops.image(x, out, image).unwrap());
        }
        let x = values(1, frames * bands * channels);
        let flipped: Vec<f32> = (0..x.len())
            .map(|at| (at / (bands * channels), at / bands % channels, at % bands))
            .map(|(frame, channel, band)| x[(frame * bands + band) * channels + channel])
            .collect();
        compare(&floats, &x, &[], &flipped, |ops, x, out| ops.flip(x, out, [frames, bands, channels]).unwrap());
    }
}
