//! GPU에 놓은 가중치 행렬과 행렬곱.
//!
//! 가중치는 행 순서로 놓는다. 값은 32개마다 32바이트(8비트)나 16바이트(4비트)이고, 4비트는 앞의 16개가 바이트의 아래, 뒤의
//! 16개가 위 4비트에 있다. 배율은 다른 버퍼에 32개마다 하나씩 fp16으로 놓고, 4비트는 배율 다음에 최솟값도 놓는다.

use super::{Gpu, Shader};
use crate::{
    Result,
    kernels::{
        self, BLOCK, Lane, Packing, Pool, Shared, Source, read_block,
        vec::{f16_to_f32, f32_to_f16},
    },
};

/// 계산 하나에 맡기는 곱셈의 수. 가장 느린 내장 GPU에서도 화면이 멈추지 않을 만큼 작게 둔다.
const MOST: usize = 1 << 29;
/// `many.hlsl`의 group 하나가 계산하는 출력의 행과 열의 수.
const TILE: usize = 32;
/// `few.hlsl`의 group 하나가 계산하는 출력의 수. 출력은 이것의 배수로 나눈다.
const ROWS: usize = 64;
/// 입력이 이보다 적으면 `few.hlsl`로 곱한다.
const FEW: usize = 4;
/// 한꺼번에 GPU로 옮기는 가중치 값의 수.
const PIECE: usize = 1 << 25;

/// GPU에 있는 가중치 행렬. `rows`는 출력의 크기, `cols`는 입력의 크기다.
pub struct Matrix<G: Gpu> {
    rows: usize,
    cols: usize,
    four: bool,
    values: G::Buffer,
    scales: G::Buffer,
}

/// 양자화한 입력을 두는 자리. 크기가 같거나 작은 입력에 되풀이해 쓴다.
pub struct Inputs<G: Gpu> {
    len: usize,
    values: G::Buffer,
    scales: G::Buffer,
}

impl<G: Gpu> Inputs<G> {
    /// `len`은 입력의 행 수와 크기를 곱한 값의 최댓값이다.
    pub fn new(gpu: &mut G, len: usize) -> Result<Self> {
        let len = len.next_multiple_of(BLOCK);
        Ok(Self { len, values: gpu.buffer(len)?, scales: gpu.buffer(len / BLOCK * 8)? })
    }
}

/// 따로 올리는 두 부분.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Values,
    Scales,
}

impl Part {
    /// 값 32개가 차지하는 바이트.
    fn bytes(self, packing: Packing) -> usize {
        match (self, packing) {
            (Self::Values, Packing::Q8) => 32,
            (Self::Values, _) => 16,
            (Self::Scales, Packing::Q8) => 2,
            (Self::Scales, _) => 4,
        }
    }
}

/// 묶음마다 `take`가 꺼낸 바이트를 이어서 적는다.
fn put<const FROM: usize, const TO: usize>(row: &[[u8; FROM]], out: &mut [u8], take: impl Fn(&[u8; FROM]) -> [u8; TO]) {
    out.as_chunks_mut().0.iter_mut().zip(row).for_each(|(out, block)| *out = take(block));
}

/// 묶음을 하나씩 풀어서 적는다.
fn put_lanes(packing: Packing, part: Part, out: &mut [u8], lane_of: impl Fn(usize) -> Lane) {
    for (block, out) in out.chunks_exact_mut(part.bytes(packing)).enumerate() {
        let lane = lane_of(block);
        let bytes = lane.values.map(i8::cast_unsigned);
        let ([a, b], [c, d]) = (lane.scale.to_le_bytes(), lane.least.to_le_bytes());
        match (part, packing) {
            (Part::Values, Packing::Q8) => out.copy_from_slice(&bytes),
            // 앞의 16개가 아래, 뒤의 16개가 위 4비트다.
            (Part::Values, _) => {
                out.copy_from_slice(&std::array::from_fn::<_, 16, _>(|i| bytes[i] | bytes[i + 16] << 4));
            }
            (Part::Scales, _) => out.copy_from_slice(&[a, b, c, d][..out.len()]),
        }
    }
}

impl<G: Gpu> Matrix<G> {
    /// 원본을 GPU에 올린다. `sources`는 위에서 아래로 이어 붙인다. 형식은 CPU의 [`Matrix`](crate::kernels::Matrix)와 같은
    /// 기준으로 고르므로 가중치의 값이 같다.
    pub fn load(gpu: &mut G, pool: &mut Pool, cols: usize, sources: &[(usize, Source)]) -> Result<Self> {
        let packing = if Packing::of(sources) == Packing::Q8 { Packing::Q8 } else { Packing::Q4 };
        // 원본마다 첫 행의 번호.
        let mut firsts = Vec::new();
        let mut rows = 0;
        for &(count, source) in sources {
            source.check(cols, count)?;
            firsts.push(rows);
            rows += count;
        }
        let row_of = |row: usize| {
            let source = firsts.partition_point(|first| *first <= row) - 1;
            (sources[source].1, row - firsts[source])
        };
        Self::fill(gpu, pool, [rows, cols], packing, |row, part, out| {
            let (source, row) = row_of(row);
            let blocks = cols / BLOCK;
            match (source, packing) {
                // 묶음마다 배율과 값이 이어져 있고 값의 배치가 GPU의 것과 같다.
                (Source::Q8_0(bytes), Packing::Q8) => {
                    let row = bytes[row * blocks * 34..][..blocks * 34].as_chunks::<34>().0;
                    match part {
                        Part::Values => put(row, out, |block| block[2..].as_chunks::<BLOCK>().0[0]),
                        Part::Scales => put(row, out, |block| [block[0], block[1]]),
                    }
                }
                (Source::Q4_0(bytes), Packing::Q4) if part == Part::Values => {
                    let row = bytes[row * blocks * 18..][..blocks * 18].as_chunks::<18>().0;
                    put(row, out, |block| block[2..].as_chunks::<16>().0[0]);
                }
                _ => put_lanes(packing, part, out, |block| read_block(source, packing, cols, row, block)),
            }
        })
    }

    /// 커널이 읽는 순서로 놓은 행렬을 올린다. 원본을 지우고 놓은 것만 남긴 모델에서 쓴다. 가중치의 값은 그대로다.
    pub fn copy(gpu: &mut G, pool: &mut Pool, from: &kernels::Matrix) -> Result<Self> {
        let packing = if from.packing() == Packing::Q8 { Packing::Q8 } else { Packing::Q4 };
        Self::fill(gpu, pool, [from.rows(), from.cols()], packing, |row, part, out| {
            if part == Part::Values {
                for (block, out) in out.chunks_exact_mut(part.bytes(packing)).enumerate() {
                    out.as_chunks_mut()
                        .0
                        .iter_mut()
                        .zip(from.pieces(row, block))
                        .for_each(|(out, piece)| *out = *piece);
                }
                return;
            }
            put_lanes(packing, part, out, |block| {
                let mut lane = from.lane(row, block);
                if from.packing() == Packing::S4 {
                    // 값은 `배율 * (digit - 8)`이다. 8을 곱해도 fp16에서 반올림하지 않는다.
                    lane.least = f32_to_f16(-8.0 * f16_to_f32(lane.scale));
                }
                lane
            });
        })
    }

    /// `write(행, 부분, 자리)`가 적은 가중치를 올린다. `packing`은 `Q8`이나 `Q4`다.
    fn fill(
        gpu: &mut G,
        pool: &mut Pool,
        [rows, cols]: [usize; 2],
        packing: Packing,
        write: impl Fn(usize, Part, &mut [u8]) + Sync,
    ) -> Result<Self> {
        if cols == 0 || !cols.is_multiple_of(BLOCK) {
            return Err("the width of a weight on the GPU must be a multiple of 32".into());
        }
        let (four, step) = (packing == Packing::Q4, (PIECE / cols).max(1));
        let mut upload = |part: Part| -> Result<G::Buffer> {
            let row_bytes = cols / BLOCK * part.bytes(packing);
            let to = gpu.weights((rows * row_bytes).next_multiple_of(4))?;
            for first in (0..rows).step_by(step) {
                let count = step.min(rows - first);
                gpu.fill(&to, first * row_bytes, count * row_bytes, &mut |space| {
                    let out = Shared::new(space);
                    pool.run(&|worker| {
                        for row in worker.chunks(count, 8).flatten() {
                            // SAFETY: 행마다 자기 자리에만 쓴다.
                            let out = unsafe { out.get_mut(row * row_bytes..(row + 1) * row_bytes) };
                            write(first + row, part, out);
                        }
                    });
                })?;
            }
            Ok(to)
        };
        let (values, scales) = (upload(Part::Values)?, upload(Part::Scales)?);
        Ok(Self { rows, cols, four, values, scales })
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    /// 입력 `n`행(`x[n][cols]`, f32)을 양자화한다. 같은 입력에 여러 행렬을 곱할 때는 한 번만 부른다.
    pub fn quantize(&self, gpu: &mut G, x: &G::Buffer, n: usize, to: &Inputs<G>) -> Result<()> {
        let len = n * self.cols;
        if len > to.len || len * size_of::<f32>() > gpu.len(x) {
            return Err(format!("{len} inputs do not fit in a buffer").into());
        }
        let blocks = len / BLOCK;
        // 한 방향의 group은 65535개까지다.
        for first in (0..blocks).step_by(1 << 21) {
            let count = (blocks - first).min(1 << 21);
            let groups = [count.div_ceil(64) as u32, 1];
            gpu.run(
                Shader::Quantize,
                count * BLOCK * 4,
                &[first as u32, count as u32],
                &[x],
                &[&to.values, &to.scales],
                groups,
            )?;
        }
        Ok(())
    }

    /// [`quantize`](Self::quantize)한 입력 `n`행에 곱한 `out[n][rows]`(f32)를 쓴다.
    pub fn mul(&self, gpu: &mut G, x: &Inputs<G>, n: usize, out: &G::Buffer) -> Result<()> {
        if n * self.cols > x.len || n * self.rows * size_of::<f32>() > gpu.len(out) {
            return Err(format!("{n} rows do not fit in a buffer").into());
        }
        let reads = [&self.values, &self.scales, &x.values, &x.scales];
        // 출력이 많으면 출력도 나눈다. `many.hlsl`은 입력이 적어도 묶음 하나만큼 걸린다.
        let row_step = (MOST / (self.cols * TILE) / ROWS * ROWS).max(ROWS).min(self.rows.max(1));
        let step = (MOST / (row_step * self.cols) / TILE * TILE).max(TILE);
        for first in (0..n).step_by(step) {
            let count = step.min(n - first);
            for from in (0..self.rows).step_by(row_step) {
                let rows = row_step.min(self.rows - from);
                let numbers = [self.rows, self.cols, first, count, from, rows].map(|x| x as u32);
                let (shader, groups) = match (count < FEW, self.four) {
                    (true, false) => (Shader::Few8, [rows.div_ceil(ROWS), count]),
                    (true, true) => (Shader::Few4, [rows.div_ceil(ROWS), count]),
                    (false, false) => (Shader::Many8, [rows.div_ceil(TILE), count.div_ceil(TILE)]),
                    (false, true) => (Shader::Many4, [rows.div_ceil(TILE), count.div_ceil(TILE)]),
                };
                gpu.run(shader, rows * self.cols * count, &numbers, &reads, &[out], groups.map(|x| x as u32))?;
            }
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{
        super::{
            Gpu,
            d3d12::tests::{complaints, device},
        },
        Inputs, Matrix,
    };
    use crate::kernels::{self, Pool, Shared, Source};

    /// 값이 고르게 흩어진 난수.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 32) as u32
        }

        fn floats(&mut self, len: usize) -> Vec<f32> {
            (0..len).map(|_| (f64::from(self.next()) / f64::from(u32::MAX) * 4.0 - 2.0) as f32).collect()
        }

        /// GGUF에 저장된 모양의 가중치. 묶음마다 앞의 `halves`개의 fp16이 배율이다.
        fn weights(&mut self, blocks: usize, halves: usize, bytes: usize) -> Vec<u8> {
            let mut all = Vec::new();
            for _ in 0..blocks {
                (0..halves).for_each(|_| all.extend((0x1000 + (self.next() % 0x800) as u16).to_le_bytes()));
                // Q8_0에는 -128이 없다.
                all.extend((0..bytes).map(|_| (self.next() as u8).max(1) ^ 0x80));
            }
            all
        }
    }

    fn bytes(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|value| value.to_le_bytes()).collect()
    }

    /// 입력의 수를 바꿔 가며 CPU의 결과와 비교한다.
    fn compare(cols: usize, sources: &[(usize, Source)], counts: &[usize]) {
        let (mut gpu, mut pool) = (device(), Pool::new(2));
        let cpu = kernels::Matrix::pack(&mut pool, cols, sources).unwrap();
        let loaded = Matrix::load(&mut gpu, &mut pool, cols, sources).unwrap();
        // 커널의 순서로 놓은 것을 올려도 같다.
        let copied = Matrix::copy(&mut gpu, &mut pool, &cpu).unwrap();
        for matrix in [loaded, copied] {
            assert_eq!((matrix.rows(), matrix.cols()), (cpu.rows(), cols));
            let most = counts.iter().copied().max().unwrap();
            let inputs = Inputs::new(&mut gpu, most * cols).unwrap();
            let mut random = Random(99);
            for &n in counts {
                let mut x = random.floats(n * cols);
                // 모두 0인 묶음의 배율은 0이다.
                x[..32].fill(0.0);
                let mut expected = vec![0f32; n * cpu.rows()];
                let mut scratch = vec![0u8; cpu.scratch(n)];
                let from = gpu.buffer(x.len() * 4).unwrap();
                gpu.upload(&from, 0, &bytes(&x)).unwrap();
                {
                    let (x, out) = (Shared::new(&mut x), Shared::new(&mut expected));
                    let scratch = Shared::new(&mut scratch);
                    // SAFETY: 배열은 이 함수에서만 쓴다.
                    pool.run(&|worker| unsafe { cpu.mul(worker, x, n, out, scratch) });
                }
                let out = gpu.buffer(expected.len() * 4).unwrap();
                matrix.quantize(&mut gpu, &from, n, &inputs).unwrap();
                matrix.mul(&mut gpu, &inputs, n, &out).unwrap();
                let mut got = vec![0; expected.len() * 4];
                gpu.read(&out, 0, &mut got).unwrap();
                let got: Vec<f32> = got.as_chunks().0.iter().map(|bytes| f32::from_le_bytes(*bytes)).collect();
                let largest = expected.iter().fold(0f32, |most, value| most.max(value.abs()));
                assert!(largest > 0.0);
                for (i, (got, expected)) in got.iter().zip(&expected).enumerate() {
                    assert!(
                        (got - expected).abs() <= largest * 1e-6,
                        "{n} rows, output {i}: {got}, expected {expected}"
                    );
                }
            }
        }
        assert_eq!(complaints(&gpu).unwrap_or_default(), Vec::<String>::new());
    }

    #[test]
    fn splits_a_wide_output() {
        // 출력이 많아 한 번에 계산하지 않는다.
        let (rows, cols) = (70_000, 256);
        assert!(rows * cols * super::TILE > super::MOST);
        let mut random = Random(3);
        compare(cols, &[(rows, Source::Q4_0(&random.weights(rows * cols / 32, 1, 16)))], &[1, 5]);
    }

    const COUNTS: [usize; 6] = [1, 3, 4, 32, 33, 70];

    #[test]
    fn multiplies_eight_bit_weights_like_the_cpu() {
        let mut random = Random(1);
        let (first, second) = (random.weights(37 * 9, 1, 32), random.floats(8 * 288));
        compare(288, &[(37, Source::Q8_0(&first)), (8, Source::F32(&second))], &COUNTS);
    }

    #[test]
    fn multiplies_four_bit_weights_like_the_cpu() {
        let mut random = Random(2);
        compare(160, &[(67, Source::Q4_0(&random.weights(67 * 5, 1, 16)))], &COUNTS);
        compare(512, &[(33, Source::Q4K(&random.weights(33 * 2, 2, 140)))], &COUNTS);
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let (mut gpu, mut pool) = (device(), Pool::new(1));
        let values = vec![1f32; 64 * 4];
        let mut load = |gpu: &mut _, cols, rows| Matrix::load(gpu, &mut pool, cols, &[(rows, Source::F32(&values))]);
        let matrix = load(&mut gpu, 64, 4).unwrap();
        assert!(load(&mut gpu, 64, 5).is_err());
        assert!(load(&mut gpu, 16, 16).is_err());
        let (x, out) = (gpu.buffer(2 * 64 * 4).unwrap(), gpu.buffer(4 * 4).unwrap());
        let inputs = Inputs::new(&mut gpu, 2 * 64).unwrap();
        gpu.upload(&x, 0, &bytes(&[1.0; 128])).unwrap();
        assert!(matrix.quantize(&mut gpu, &x, 3, &inputs).is_err());
        matrix.quantize(&mut gpu, &x, 2, &inputs).unwrap();
        assert!(matrix.mul(&mut gpu, &inputs, 2, &out).is_err());
        assert!(matrix.mul(&mut gpu, &inputs, 1, &out).is_ok());
    }
}
