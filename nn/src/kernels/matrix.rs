//! 가중치 행렬과 행렬곱.
//!
//! 입력도 32개마다 배율 하나로 양자화해 정수끼리 곱하고, block마다 두 배율을 곱해 f32로 더한다.

use std::{ops::Range, sync::Arc};

use super::{
    Pool, Shared, Worker,
    cpu::{Cpu, cpu},
    packed::{self, BLOCK, PANEL, PANEL_BLOCK},
    vec::{f16_to_f32, f32_to_f16},
};

/// 양자화한 입력에서 행 하나의 block이 차지하는 바이트: f32 배율과 i8 32개. 행 4개를 번갈아 놓아도 합은 같다.
const ROW_BLOCK: usize = 4 + BLOCK;
/// `mul4`가 함께 계산하는 입력 행의 수.
const GROUP: usize = 4;
/// 한꺼번에 양자화하는 입력 행의 수. 양자화한 입력이 L2 cache에 남아 있어야 panel마다 다시 읽을 수 있다.
const BATCH: usize = 256;
/// 작업 공간의 시작을 맞추는 바이트.
const ALIGN: usize = 64;

/// 행렬로 만들 원본. 값은 행 순서로 놓여 있고, 바이트는 GGUF에 저장된 모양 그대로다.
#[derive(Clone, Copy)]
pub enum Source<'a> {
    F32(&'a [f32]),
    F16(&'a [u8]),
    Q8_0(&'a [u8]),
    Q4K(&'a [u8]),
    Q5K(&'a [u8]),
    Q6K(&'a [u8]),
}

/// 가중치가 있는 메모리. 파일을 mmap한 것도 된다.
type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// 커널이 읽는 순서로 놓은 가중치 행렬. `rows`는 출력의 크기, `cols`는 입력의 크기다. 형식은 `packed.rs`에 있다.
pub struct Matrix {
    rows: usize,
    cols: usize,
    data: Bytes,
    range: Range<usize>,
}

/// 16바이트로 정렬된 메모리.
struct Aligned(Vec<u128>);

impl Aligned {
    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: u128의 배열을 바이트로 본다. 모든 비트 값이 올바르다.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), size_of_val(&self.0[..])) }
    }
}

impl AsRef<[u8]> for Aligned {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: 위와 같다.
        unsafe { std::slice::from_raw_parts(self.0.as_ptr().cast(), size_of_val(&self.0[..])) }
    }
}

impl Matrix {
    /// 원본을 양자화해 다시 놓는다. `sources`는 위에서 아래로 이어 붙인다.
    ///
    /// q, k, v처럼 같은 입력에 곱하는 행렬을 하나로 묶으면 입력을 한 번만 양자화한다.
    pub fn pack(pool: &mut Pool, cols: usize, sources: &[(usize, Source)]) -> crate::Result<Self> {
        let blocks = cols.div_ceil(BLOCK);
        let mut rows = 0;
        // 원본마다 첫 행의 번호.
        let mut firsts = Vec::new();
        for &(count, source) in sources {
            let (len, expected) = match source {
                Source::F32(values) => (values.len(), count * cols),
                Source::F16(bytes) => (bytes.len(), count * cols * 2),
                Source::Q8_0(bytes) => (bytes.len(), count * blocks * (2 + BLOCK)),
                _ => return Err("unsupported weight type".into()),
            };
            if len != expected {
                return Err(format!("a weight has {len} values or bytes, expected {expected}").into());
            }
            firsts.push(rows);
            rows += count;
        }

        let mut data = Aligned(vec![0; packed::size(rows, cols) / size_of::<u128>()]);
        let out = Shared::new(data.bytes());
        let panel_bytes = blocks * PANEL_BLOCK;
        pool.run(&|worker| {
            for panel in worker.chunks(rows.div_ceil(PANEL), 4).flatten() {
                // SAFETY: panel마다 자기 자리에만 쓴다.
                let out = unsafe { out.get_mut(panel * panel_bytes..(panel + 1) * panel_bytes) };
                for row in panel * PANEL..rows.min((panel + 1) * PANEL) {
                    let source = firsts.partition_point(|first| *first <= row) - 1;
                    let (source, row_in_source) = (sources[source].1, row - firsts[source]);
                    for (block, out) in out.as_chunks_mut::<PANEL_BLOCK>().0.iter_mut().enumerate() {
                        let (scale, values) = read_block(source, cols, row_in_source, block);
                        packed::write(out, row % PANEL, scale, &values);
                    }
                }
            }
        });
        let range = 0..packed::size(rows, cols);
        Ok(Self { rows, cols, data: Arc::new(data), range })
    }

    /// [`bytes`](Self::bytes)로 저장해 둔 행렬을 복사하지 않고 쓴다. 행렬은 `data`의 `start`바이트에서 시작한다.
    pub fn from_bytes(rows: usize, cols: usize, data: Bytes, start: usize) -> crate::Result<Self> {
        let range = start..start.checked_add(packed::size(rows, cols)).ok_or("a packed weight is too large")?;
        let bytes = (*data).as_ref().get(range.clone()).ok_or("a packed weight is out of the file")?;
        if !bytes.as_ptr().cast::<u128>().is_aligned() {
            return Err("a packed weight is not aligned to 16 bytes".into());
        }
        Ok(Self { rows, cols, data, range })
    }

    /// 다시 놓은 가중치. 파일에 그대로 적어 두면 다음에는 [`from_bytes`](Self::from_bytes)로 바로 쓴다.
    pub fn bytes(&self) -> &[u8] {
        &(*self.data).as_ref()[self.range.clone()]
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    /// 입력 `n`행을 곱할 때 필요한 작업 공간의 바이트 수.
    pub fn scratch(&self, n: usize) -> usize {
        n.min(BATCH).next_multiple_of(GROUP) * self.cols.div_ceil(BLOCK) * ROW_BLOCK + ALIGN
    }

    /// `row`행을 f32로 되돌린다. 토큰 embedding을 읽는 데 쓴다.
    pub fn row(&self, row: usize, out: &mut [f32]) {
        assert!(row < self.rows);
        let panel_bytes = self.cols.div_ceil(BLOCK) * PANEL_BLOCK;
        let (panel, lane) = (&self.bytes()[row / PANEL * panel_bytes..][..panel_bytes], row % PANEL);
        for (out, block) in out[..self.cols].chunks_mut(BLOCK).zip(panel.as_chunks::<PANEL_BLOCK>().0) {
            let scale = f16_to_f32(u16::from_le_bytes([block[lane * 2], block[lane * 2 + 1]]));
            for (out, values) in out.chunks_mut(8).zip(block[packed::at(lane, 0)..].chunks(PANEL * 8)) {
                out.iter_mut().zip(values).for_each(|(out, value)| *out = f32::from(value.cast_signed()) * scale);
            }
        }
    }

    /// 입력 `n`행(`x[n][cols]`)에 곱한 `out[n][rows]`를 쓴다.
    ///
    /// 모든 스레드가 같은 인자로 부르고, 돌아온 뒤에는 `out`을 모두 읽을 수 있다. 부르기 전에 `x`를 쓴 스레드와
    /// barrier로 맞춰 두어야 한다.
    ///
    /// # Safety
    /// 부르는 동안 `x`에 쓰거나 `out`과 `scratch`를 쓰는 다른 코드가 없어야 한다.
    pub unsafe fn mul(&self, worker: &Worker, x: Shared<f32>, n: usize, out: Shared<f32>, scratch: Shared<u8>) {
        // SAFETY: 부르는 쪽이 보장한다.
        unsafe { self.mul_on(cpu(), worker, x, n, out, scratch) };
    }

    /// # Safety
    /// [`mul`](Self::mul)과 같고, `cpu`가 이 기기에서 실행할 수 있는 것이어야 한다.
    unsafe fn mul_on(
        &self,
        cpu: &Cpu,
        worker: &Worker,
        x: Shared<f32>,
        n: usize,
        out: Shared<f32>,
        scratch: Shared<u8>,
    ) {
        assert!(x.len() >= n * self.cols && out.len() >= n * self.rows);
        for first in (0..n).step_by(BATCH) {
            // SAFETY: 부르는 쪽이 보장한다.
            unsafe { self.batch(cpu, worker, x, first..n.min(first + BATCH), out, scratch) };
        }
    }

    /// # Safety
    /// [`mul_on`](Self::mul_on)과 같다.
    unsafe fn batch(
        &self,
        cpu: &Cpu,
        worker: &Worker,
        x: Shared<f32>,
        inputs: Range<usize>,
        out: Shared<f32>,
        scratch: Shared<u8>,
    ) {
        let (rows, cols, blocks) = (self.rows, self.cols, self.cols.div_ceil(BLOCK));
        let n = inputs.len();
        let row_bytes = blocks * ROW_BLOCK;
        // 두세 행이 남으면 빈 행을 더해 `mul4`로 계산하는 편이 `mul1`을 여러 번 쓰는 것보다 빠르다.
        let groups = if cpu.mul4.is_some() { (n + 2) / GROUP } else { 0 };
        let units = groups + n.saturating_sub(groups * GROUP);
        let rows_of = |unit: usize| {
            if unit < groups {
                unit * GROUP..(unit + 1) * GROUP
            } else {
                let row = groups * GROUP + unit - groups;
                row..row + 1
            }
        };
        let skip = scratch.at(0, ALIGN).align_offset(ALIGN);
        let quantized = |row: usize, count: usize| scratch.at(skip + row * row_bytes, count * row_bytes);

        for unit in worker.chunks(units, worker.step(units)).flatten() {
            let range = rows_of(unit);
            let to = quantized(range.start, range.len());
            for (lane, row) in range.clone().enumerate() {
                let start = (inputs.start + row) * cols;
                // SAFETY: 입력을 쓰는 스레드가 없고, 묶음마다 자기 행의 자리에만 쓴다.
                unsafe {
                    let x = if row < n { x.get(start..start + cols) } else { &[] };
                    quantize(cpu, x, blocks, to, lane, range.len());
                }
            }
        }
        worker.barrier();

        let weights = self.bytes();
        let panels = rows.div_ceil(PANEL);
        for panel in worker.chunks(panels, worker.step(panels)).flatten() {
            let weights = weights[panel * blocks * PANEL_BLOCK..][..blocks * PANEL_BLOCK].as_ptr();
            let first = panel * PANEL;
            let width = PANEL.min(rows - first);
            for unit in 0..units {
                let range = rows_of(unit);
                let x = quantized(range.start, range.len()).cast_const();
                let call = |out: *mut f32, step: usize| {
                    // SAFETY: 가중치와 입력은 block이 `blocks`개이고, 출력은 아래에서 크기를 확인한 자리다.
                    unsafe {
                        match cpu.mul4 {
                            Some(mul4) if range.len() == GROUP => {
                                mul4(blocks, weights, x, out, step * size_of::<f32>());
                            }
                            _ => (cpu.mul1)(blocks, weights, x, out),
                        }
                    }
                };
                let to = |row: usize| (inputs.start + row) * rows + first;
                if width == PANEL && range.end <= n {
                    call(out.at(to(range.start), (range.len() - 1) * rows + PANEL), rows);
                    continue;
                }
                let mut spare = [0f32; PANEL * GROUP];
                call(spare.as_mut_ptr(), PANEL);
                for (row, spare) in range.take_while(|row| *row < n).zip(spare.as_chunks::<PANEL>().0) {
                    // SAFETY: panel과 입력 행마다 쓰는 자리가 다르다.
                    unsafe { out.get_mut(to(row)..to(row) + width) }.copy_from_slice(&spare[..width]);
                }
            }
        }
        worker.barrier();
    }
}

/// 원본의 행 `row`에서 `block`번째 값 32개를 읽는다. 모자라는 값은 0이다.
fn read_block(source: Source, cols: usize, row: usize, block: usize) -> (u16, [i8; BLOCK]) {
    let start = row * cols + block * BLOCK;
    let count = BLOCK.min(cols - block * BLOCK);
    let mut values = [0f32; BLOCK];
    match source {
        Source::Q8_0(bytes) => {
            const BYTES: usize = 2 + BLOCK;
            let bytes = &bytes[(row * cols.div_ceil(BLOCK) + block) * BYTES..][..BYTES];
            return (
                u16::from_le_bytes([bytes[0], bytes[1]]), //
                std::array::from_fn(|i| bytes[2 + i].cast_signed()),
            );
        }
        Source::F32(source) => values[..count].copy_from_slice(&source[start..start + count]),
        Source::F16(source) => {
            for (value, bytes) in values.iter_mut().zip(source[start * 2..][..count * 2].as_chunks::<2>().0) {
                *value = f16_to_f32(u16::from_le_bytes(*bytes));
            }
        }
        Source::Q4K(_) | Source::Q5K(_) | Source::Q6K(_) => unreachable!("rejected by Matrix::pack"),
    }
    let max = values.iter().fold(0f32, |max, value| max.max(value.abs()));
    let scale = f32_to_f16(max / 127.0);
    // 배율을 fp16으로 반올림한 뒤에 나누어야 되돌린 값이 원래 값에 가장 가깝다.
    let inverse = if f16_to_f32(scale) > 0.0 { 1.0 / f16_to_f32(scale) } else { 0.0 };
    (scale, values.map(|value| (value * inverse).round_ties_even().clamp(-127.0, 127.0) as i8))
}

/// 행 하나를 양자화해, 행 `lanes`개를 번갈아 놓는 자리의 `lane`번째에 적는다. 모자라는 값은 0으로 본다.
///
/// # Safety
/// `to`에서 행 `lanes`개의 자리를 쓸 수 있어야 한다.
unsafe fn quantize(cpu: &Cpu, x: &[f32], blocks: usize, to: *mut u8, lane: usize, lanes: usize) {
    let (whole, rest) = x.as_chunks::<BLOCK>();
    let write = |block: usize, count: usize, x: *const f32| {
        // SAFETY: `block + count`는 `blocks`를 넘지 않는다.
        unsafe {
            let at = to.add(block * ROW_BLOCK * lanes);
            let (scale, values) = (at.add(lane * 4), at.add(lanes * 4 + lane * 8));
            (cpu.quantize)(count, x, scale, values, lanes * 8, ROW_BLOCK * lanes);
        }
    };
    write(0, whole.len(), x.as_ptr());
    let mut last = [0f32; BLOCK];
    last[..rest.len()].copy_from_slice(rest);
    for block in whole.len()..blocks {
        write(block, 1, last.as_ptr());
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{cpu::available, scalar::SCALAR, vec::tests::Random},
        *,
    };

    fn multiply(cpu: &Cpu, matrix: &Matrix, threads: usize, x: &mut [f32], n: usize) -> Vec<f32> {
        let mut out = vec![f32::NAN; n * matrix.rows()];
        let mut scratch = vec![0; matrix.scratch(n)];
        let (x, shared, scratch) = (Shared::new(x), Shared::new(&mut out), Shared::new(&mut scratch));
        // SAFETY: 배열은 이 호출에서만 쓴다.
        Pool::new(threads).run(&|worker| unsafe { matrix.mul_on(cpu, worker, x, n, shared, scratch) });
        out
    }

    /// 배율에 0, 비정규 수, fp16의 가장 큰 값, 음수를 섞고 i8의 모든 값을 쓰는 Q8_0 가중치.
    fn weights(rows: usize, cols: usize, random: &mut Random) -> Vec<u8> {
        let mut source = vec![0u8; rows * cols.div_ceil(BLOCK) * (BLOCK + 2)];
        for (index, block) in source.chunks_mut(BLOCK + 2).enumerate() {
            let scale = match index % 7 {
                0 => 0,
                1 => 1,
                2 => 0x7bff,
                3 => 0x8400,
                _ => 0x1000 + (random.next() % 0x1000) as u16,
            };
            block[..2].copy_from_slice(&scale.to_le_bytes());
            for value in &mut block[2..] {
                *value = if index % 5 == 0 { 0x80 } else { random.next() as u8 };
            }
        }
        source
    }

    #[test]
    fn every_cpu_and_thread_count_gives_the_same_bits() {
        let mut random = Random(1);
        for (rows, cols, n) in [
            (1, 1, 1),
            (8, 32, 4),
            (7, 31, 3),
            (9, 33, 5),
            (64, 256, 1),
            (100, 100, 6),
            (33, 512, 11),
            (256, 320, 7),
            (16, 64, 600),
            (3, 40, 90),
        ] {
            let source = weights(rows, cols, &mut random);
            let matrix = Matrix::pack(&mut Pool::new(3), cols, &[(rows, Source::Q8_0(&source))]).unwrap();
            let mut x: Vec<f32> = (0..n * cols).map(|_| random.normal()).collect();
            for (index, x) in x.chunks_mut(BLOCK).enumerate() {
                let by = [1.0, 0.0, 1e-35, 1e20, 1e-3][index % 5];
                x.iter_mut().for_each(|x| *x *= by);
            }
            let expected = multiply(&SCALAR, &matrix, 1, &mut x, n);
            for cpu in available() {
                for threads in [1, 3, 8] {
                    let out = multiply(cpu, &matrix, threads, &mut x, n);
                    for (i, (a, b)) in out.iter().zip(&expected).enumerate() {
                        assert_eq!(a.to_bits(), b.to_bits(), "{} {rows}x{cols}x{n} [{i}]: {a} {b}", cpu.name);
                    }
                }
            }
        }
    }

    #[test]
    fn rows_do_not_depend_on_the_batch_or_the_threads() {
        let (rows, cols, n) = (83, 96, 7);
        let wave = |step: f32, len: usize| (0..len).map(|i| (i as f32 * step).sin()).collect::<Vec<_>>();
        let (weights, mut x) = (wave(0.37, rows * cols), wave(0.71, n * cols));
        let matrix = Matrix::pack(&mut Pool::new(2), cols, &[(rows, Source::F32(&weights))]).unwrap();
        for cpu in available() {
            let all = multiply(cpu, &matrix, 4, &mut x, n);
            for index in 0..n {
                let one = multiply(cpu, &matrix, 1, &mut x[index * cols..(index + 1) * cols], 1);
                assert_eq!(one, all[index * rows..(index + 1) * rows]);
                for (row, value) in one.iter().enumerate() {
                    let exact: f32 = (0..cols).map(|c| weights[row * cols + c] * x[index * cols + c]).sum();
                    assert!((value - exact).abs() < 0.15, "{value} {exact}");
                }
            }
        }
    }

    #[test]
    fn sources_are_stacked_and_survive_saving() {
        let mut random = Random(2);
        let cols = 40;
        let floats: Vec<f32> = (0..5 * cols).map(|_| random.normal()).collect();
        let halves: Vec<u8> = floats.iter().flat_map(|value| f32_to_f16(*value).to_le_bytes()).collect();
        let sources = [(5, Source::F32(&floats)), (5, Source::F16(&halves))];
        let matrix = Matrix::pack(&mut Pool::new(2), cols, &sources).unwrap();
        let mut file = Aligned(vec![0; 1 + matrix.bytes().len() / 16]);
        file.bytes()[16..].copy_from_slice(matrix.bytes());
        let file: Bytes = Arc::new(file);
        let loaded = Matrix::from_bytes(10, cols, file.clone(), 16).unwrap();
        let mut row = vec![0f32; cols];
        for index in 0..10 {
            loaded.row(index, &mut row);
            for (a, b) in row.iter().zip(&floats[index % 5 * cols..]) {
                assert!((a - b).abs() < 0.02, "{a} {b}");
            }
        }
        assert!(Matrix::from_bytes(10, cols, file.clone(), 8).is_err());
        assert!(Matrix::from_bytes(10, cols, file.clone(), 32).is_err());
        assert!(Matrix::from_bytes(10, cols, file, usize::MAX).is_err());
        assert!(Matrix::pack(&mut Pool::new(1), cols, &[(6, Source::F32(&floats))]).is_err());
    }
}
