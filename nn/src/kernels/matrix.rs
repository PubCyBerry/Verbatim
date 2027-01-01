//! 가중치 행렬과 행렬곱.
//!
//! 입력도 32개마다 배율 하나로 양자화해 정수끼리 곱하고, block마다 두 배율을 곱해 f32로 더한다. 4비트 가중치는 block마다
//! 최솟값이 있어서, 최솟값과 입력의 합을 곱한 것도 더한다.

use std::{ops::Range, sync::Arc};

use super::{
    Pool, Shared, Worker,
    cpu::{Cpu, cpu},
    packed::{BLOCK, Lane, PANEL, Packing},
    vec::{f16_to_f32, f32_to_f16},
};
use crate::unpack::{self, five_bits, six_bits};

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
    Q4_0(&'a [u8]),
    Q8_0(&'a [u8]),
    Q4K(&'a [u8]),
    Q5K(&'a [u8]),
    Q6K(&'a [u8]),
}

impl Source<'_> {
    /// 길이가 `rows` × `cols`개의 값과 맞는지 본다.
    pub(crate) fn check(self, cols: usize, rows: usize) -> crate::Result<()> {
        let blocks = cols.div_ceil(BLOCK);
        let (len, expected) = match self {
            Self::F32(values) => (values.len(), rows * cols),
            Self::F16(bytes) => (bytes.len(), rows * cols * 2),
            Self::Q8_0(bytes) => (bytes.len(), rows * blocks * (2 + BLOCK)),
            Self::Q4_0(bytes) => (bytes.len(), rows * blocks * BLOCK_Q4),
            Self::Q4K(bytes) if cols.is_multiple_of(SUPER) => (bytes.len(), rows * cols / SUPER * SUPER_Q4),
            Self::Q5K(bytes) if cols.is_multiple_of(SUPER) => (bytes.len(), rows * cols / SUPER * unpack::Q5K),
            Self::Q6K(bytes) if cols.is_multiple_of(SUPER) => (bytes.len(), rows * cols / SUPER * unpack::Q6K),
            _ => return Err("unsupported weight type".into()),
        };
        if len != expected {
            return Err(format!("a weight has {len} values or bytes, expected {expected}").into());
        }
        Ok(())
    }

    /// 한 행이 `cols`개인 원본의 행 `row`를 f32로 읽는다. `out`의 길이는 `cols`다.
    pub(crate) fn read(self, cols: usize, row: usize, out: &mut [f32]) {
        for (block, out) in out[..cols].chunks_mut(BLOCK).enumerate() {
            out.copy_from_slice(&read_values(self, cols, row, block)[..out.len()]);
        }
    }
}

/// Q4_K에서 배율과 최솟값을 양자화한 단위: 값 256개.
const SUPER: usize = 256;
/// 값 256개의 바이트: fp16 배율, fp16 최솟값, 6비트 배율과 최솟값 8개씩, 4비트 값.
const SUPER_Q4: usize = 2 + 2 + 12 + SUPER / 2;
/// Q4_0의 값 32개의 바이트: fp16 배율, 4비트 값.
const BLOCK_Q4: usize = 2 + BLOCK / 2;

impl Packing {
    /// 원본이 모두 Q4_0이거나 Q4_K이면 4비트로 놓고, 아니면 8비트로 놓는다.
    pub fn of(sources: &[(usize, Source)]) -> Self {
        if !sources.is_empty() && sources.iter().all(|(_, source)| matches!(source, Source::Q4_0(_))) {
            return Self::S4;
        }
        let is_q4 = |source: &Source| matches!(source, Source::Q4K(_) | Source::Q4_0(_));
        let all_q4 = !sources.is_empty() && sources.iter().all(|(_, source)| is_q4(source));
        if all_q4 { Self::Q4 } else { Self::Q8 }
    }

    /// 양자화한 입력에서 block의 값 앞에 있는 바이트: f32 배율, 그리고 4비트에서는 배율을 곱한 값의 합. `S4`의 가중치는 8을 빼야
    /// 하므로 합에 -8도 곱해 둔다.
    const fn head(self) -> usize {
        match self {
            Self::Q8 => 4,
            Self::Q4 | Self::S4 => 8,
        }
    }

    /// 양자화한 입력에서 행 하나의 block이 차지하는 바이트. 행 4개를 번갈아 놓아도 합은 같다.
    const fn row_block(self) -> usize {
        self.head() + BLOCK
    }
}

/// 가중치가 있는 메모리. 파일을 mmap한 것도 된다.
type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// 커널이 읽는 순서로 놓은 가중치 행렬. `rows`는 출력의 크기, `cols`는 입력의 크기다. 형식은 `packed.rs`에 있다.
/// 복제해도 가중치는 함께 쓴다.
#[derive(Clone)]
pub struct Matrix {
    rows: usize,
    cols: usize,
    packing: Packing,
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
        Self::pack_as(Packing::of(sources), pool, cols, sources)
    }

    /// [`pack`](Self::pack)과 같고 형식을 정한다. 4비트가 아닌 원본을 `S4`로 놓으면 [`regrid`]로 옮긴다.
    pub fn pack_as(packing: Packing, pool: &mut Pool, cols: usize, sources: &[(usize, Source)]) -> crate::Result<Self> {
        let blocks = cols.div_ceil(BLOCK);
        let mut rows = 0;
        // 원본마다 첫 행의 번호.
        let mut firsts = Vec::new();
        for &(count, source) in sources {
            source.check(cols, count)?;
            firsts.push(rows);
            rows += count;
        }

        let mut data = Aligned(vec![0; packing.size(rows, cols) / size_of::<u128>()]);
        let out = Shared::new(data.bytes());
        let panel_bytes = blocks * packing.block();
        pool.run(&|worker| {
            for panel in worker.chunks(rows.div_ceil(PANEL), 4).flatten() {
                // SAFETY: panel마다 자기 자리에만 쓴다.
                let out = unsafe { out.get_mut(panel * panel_bytes..(panel + 1) * panel_bytes) };
                for row in panel * PANEL..rows.min((panel + 1) * PANEL) {
                    let source = firsts.partition_point(|first| *first <= row) - 1;
                    let (source, row_in_source) = (sources[source].1, row - firsts[source]);
                    for (block, out) in out.chunks_exact_mut(packing.block()).enumerate() {
                        packing.write(out, row % PANEL, &read_block(source, packing, cols, row_in_source, block));
                    }
                }
            }
        });
        let range = 0..packing.size(rows, cols);
        Ok(Self { rows, cols, packing, data: Arc::new(data), range })
    }

    /// 놓아 둔 값을 [`regrid`]로 4비트 눈금에 옮긴 행렬.
    pub(super) fn to_four_bits(&self, pool: &mut Pool) -> Self {
        let (packing, blocks) = (Packing::S4, self.cols.div_ceil(BLOCK));
        let mut data = Aligned(vec![0; packing.size(self.rows, self.cols) / size_of::<u128>()]);
        let out = Shared::new(data.bytes());
        let panel_bytes = blocks * packing.block();
        pool.run(&|worker| {
            let mut values = vec![0f32; blocks * BLOCK];
            for panel in worker.chunks(self.rows.div_ceil(PANEL), 4).flatten() {
                // SAFETY: panel마다 자기 자리에만 쓴다.
                let out = unsafe { out.get_mut(panel * panel_bytes..(panel + 1) * panel_bytes) };
                for row in panel * PANEL..self.rows.min((panel + 1) * PANEL) {
                    self.row(row, &mut values);
                    for (out, values) in out.chunks_exact_mut(packing.block()).zip(values.as_chunks().0) {
                        let (scale, values) = regrid(values);
                        packing.write(out, row % PANEL, &Lane { scale, least: 0, values });
                    }
                }
            }
        });
        let range = 0..packing.size(self.rows, self.cols);
        Self { rows: self.rows, cols: self.cols, packing, data: Arc::new(data), range }
    }

    /// [`bytes`](Self::bytes)로 저장해 둔 행렬을 복사하지 않고 쓴다. 행렬은 `data`의 `start`바이트에서 시작한다.
    pub fn from_bytes(packing: Packing, rows: usize, cols: usize, data: Bytes, start: usize) -> crate::Result<Self> {
        let range = start..start.checked_add(packing.size(rows, cols)).ok_or("a packed weight is too large")?;
        let bytes = (*data).as_ref().get(range.clone()).ok_or("a packed weight is out of the file")?;
        if !bytes.as_ptr().cast::<u128>().is_aligned() {
            return Err("a packed weight is not aligned to 16 bytes".into());
        }
        Ok(Self { rows, cols, packing, data, range })
    }

    pub fn packing(&self) -> Packing {
        self.packing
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
        n.min(BATCH).next_multiple_of(GROUP) * self.cols.div_ceil(BLOCK) * self.packing.row_block() + ALIGN
    }

    /// `row`행을 f32로 되돌린다. 토큰 embedding을 읽는 데 쓴다.
    pub fn row(&self, row: usize, out: &mut [f32]) {
        assert!(row < self.rows);
        let block = self.packing.block();
        let panel_bytes = self.cols.div_ceil(BLOCK) * block;
        let panel = &self.bytes()[row / PANEL * panel_bytes..][..panel_bytes];
        for (out, block) in out[..self.cols].chunks_mut(BLOCK).zip(panel.chunks_exact(block)) {
            let lane = self.packing.read(block, row % PANEL);
            let scale = f16_to_f32(lane.scale);
            let least = if self.packing == Packing::S4 { -8.0 * scale } else { f16_to_f32(lane.least) };
            out.iter_mut().zip(lane.values).for_each(|(out, value)| *out = f32::from(value) * scale + least);
        }
    }

    /// `row`행의 `block`번째 묶음.
    pub(crate) fn lane(&self, row: usize, block: usize) -> Lane {
        let size = self.packing.block();
        let at = (row / PANEL * self.cols.div_ceil(BLOCK) + block) * size;
        self.packing.read(&self.bytes()[at..at + size], row % PANEL)
    }

    /// `row`행의 `block`번째 묶음의 값이 놓인 8바이트 조각들. 이어 붙이면 GGUF의 Q8_0이나 Q4_0에 있는 값의 배치와 같다.
    pub(crate) fn pieces(&self, row: usize, block: usize) -> impl Iterator<Item = &[u8; 8]> {
        let size = self.packing.block();
        let at = (row / PANEL * self.cols.div_ceil(BLOCK) + block) * size;
        let values = &self.bytes()[at..at + size][self.packing.head_bytes()..];
        values.as_chunks::<8>().0.iter().skip(row % PANEL).step_by(PANEL)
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
    pub(super) unsafe fn mul_on(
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
        let packing = self.packing;
        let (row_bytes, panel_bytes) = (blocks * packing.row_block(), blocks * packing.block());
        let (mul1, mul4) = match packing {
            Packing::Q8 => (cpu.mul1, cpu.mul4),
            Packing::Q4 => (cpu.mul1_q4, cpu.mul4_q4),
            Packing::S4 => (cpu.mul1_s4, cpu.mul4_s4),
        };
        // 두세 행이 남으면 빈 행을 더해 `mul4`로 계산하는 편이 `mul1`을 여러 번 쓰는 것보다 빠르다.
        let groups = if mul4.is_some() { (n + 2) / GROUP } else { 0 };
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
                    quantize(cpu, packing, x, blocks, to, lane, range.len());
                }
            }
        }
        worker.barrier();

        let weights = self.bytes();
        let panels = rows.div_ceil(PANEL);
        for panel in worker.chunks(panels, worker.step(panels)).flatten() {
            let weights = weights[panel * panel_bytes..][..panel_bytes].as_ptr();
            let first = panel * PANEL;
            let width = PANEL.min(rows - first);
            for unit in 0..units {
                let range = rows_of(unit);
                let x = quantized(range.start, range.len()).cast_const();
                let call = |out: *mut f32, step: usize| {
                    // SAFETY: 가중치와 입력은 block이 `blocks`개이고, 출력은 아래에서 크기를 확인한 자리다.
                    unsafe {
                        match mul4 {
                            Some(mul4) if range.len() == GROUP => {
                                mul4(blocks, weights, x, out, step * size_of::<f32>());
                            }
                            _ => mul1(blocks, weights, x, out),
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
pub(crate) fn read_block(source: Source, packing: Packing, cols: usize, row: usize, block: usize) -> Lane {
    match source {
        Source::Q8_0(bytes) if packing == Packing::Q8 => {
            let (scale, values) = read_q8(bytes, row * cols.div_ceil(BLOCK) + block);
            return Lane { scale, least: 0, values };
        }
        Source::Q4K(source) if packing == Packing::Q4 => {
            let source = &source[(row * cols / SUPER + block / 8) * SUPER_Q4..][..SUPER_Q4];
            let (scale, least, values) = read_q4k(source, block % 8);
            return Lane { scale: f32_to_f16(scale), least: f32_to_f16(least), values };
        }
        Source::Q4_0(source) if packing == Packing::S4 => {
            let (scale, values) = read_q4(source, row * cols.div_ceil(BLOCK) + block);
            return Lane { scale, least: 0, values };
        }
        Source::Q4_0(source) if packing == Packing::Q4 => {
            let (scale, values) = read_q4(source, row * cols.div_ceil(BLOCK) + block);
            // 값은 `배율 * (digit - 8)`이다. 8을 곱해도 fp16에서 반올림하지 않는다.
            return Lane { scale, least: f32_to_f16(-8.0 * f16_to_f32(scale)), values };
        }
        _ => {}
    }
    let values = read_values(source, cols, row, block);
    if packing == Packing::S4 {
        let (scale, values) = regrid(&values);
        return Lane { scale, least: 0, values };
    }
    let max = values.iter().fold(0f32, |max, value| max.max(value.abs()));
    let scale = f32_to_f16(max / 127.0);
    // 배율을 fp16으로 반올림한 뒤에 나누어야 되돌린 값이 원래 값에 가장 가깝다.
    let inverse = if f16_to_f32(scale) > 0.0 { 1.0 / f16_to_f32(scale) } else { 0.0 };
    let values = values.map(|value| (value * inverse).round_ties_even().clamp(-127.0, 127.0) as i8);
    Lane { scale, least: 0, values }
}

/// 값 32개를 가장 가까운 4비트 눈금 `배율 * (digit - 8)`로 옮긴다. 돌려주는 것은 fp16 배율과 0~15인 digit이다.
///
/// 4비트로 쓸 것을 정해 두고 학습한 가중치는 처음부터 이런 눈금 위에 있다. 그래서 더 많은 비트로 저장한 값에서도 그 눈금을 찾을 수
/// 있다. 크기가 가장 큰 값은 7이나 -7, -8 가운데 하나이므로 세 경우를 모두 맞춰 보고 오차가 가장 작은 것을 고른다.
pub(crate) fn regrid(values: &[f32; BLOCK]) -> (u16, [i8; BLOCK]) {
    let max = values.iter().fold(0f32, |max, value| max.max(value.abs()));
    let mut best = (0, [8; BLOCK]);
    let mut least = values.iter().map(|value| value * value).sum::<f32>();
    for scale in [max / 8.0, max / -8.0, max / 7.0] {
        let digits = values.map(|value| (value / scale).round_ties_even().clamp(-8.0, 7.0));
        let squares: f32 = digits.iter().map(|digit| digit * digit).sum();
        if squares > 0.0 {
            // 정한 digit에 가장 잘 맞는 배율.
            let products: f32 = digits.iter().zip(values).map(|(digit, value)| digit * value).sum();
            let scale = f32_to_f16(products / squares);
            let exact = f16_to_f32(scale);
            let error = digits.iter().zip(values).map(|(digit, value)| (digit * exact - value).powi(2)).sum::<f32>();
            if error < least {
                (best, least) = ((scale, digits.map(|digit| digit as i8 + 8)), error);
            }
        }
    }
    best
}

/// 원본의 행 `row`에서 `block`번째 값 32개를 f32로 읽는다. 모자라는 값은 0이다.
fn read_values(source: Source, cols: usize, row: usize, block: usize) -> [f32; BLOCK] {
    let start = row * cols + block * BLOCK;
    let count = BLOCK.min(cols - block * BLOCK);
    let mut values = [0f32; BLOCK];
    match source {
        Source::Q8_0(bytes) => {
            let (scale, digits) = read_q8(bytes, row * cols.div_ceil(BLOCK) + block);
            values = digits.map(|digit| f16_to_f32(scale) * f32::from(digit));
        }
        Source::F32(source) => values[..count].copy_from_slice(&source[start..start + count]),
        Source::F16(source) => {
            for (value, bytes) in values.iter_mut().zip(source[start * 2..][..count * 2].as_chunks::<2>().0) {
                *value = f16_to_f32(u16::from_le_bytes(*bytes));
            }
        }
        Source::Q4K(source) => {
            let source = &source[(row * cols / SUPER + block / 8) * SUPER_Q4..][..SUPER_Q4];
            let (scale, least, digits) = read_q4k(source, block % 8);
            values = digits.map(|digit| scale * f32::from(digit) + least);
        }
        Source::Q4_0(source) => {
            let (scale, digits) = read_q4(source, row * cols.div_ceil(BLOCK) + block);
            values = digits.map(|digit| f16_to_f32(scale) * (f32::from(digit) - 8.0));
        }
        Source::Q5K(source) => {
            values = five_bits(&source[(row * cols / SUPER + block / 8) * unpack::Q5K..][..unpack::Q5K], block % 8);
        }
        Source::Q6K(source) => {
            values = six_bits(&source[(row * cols / SUPER + block / 8) * unpack::Q6K..][..unpack::Q6K], block % 8);
        }
    }
    values
}

/// Q8_0의 `index`번째 묶음에서 fp16 배율과 값 32개를 읽는다.
fn read_q8(source: &[u8], index: usize) -> (u16, [i8; BLOCK]) {
    const BYTES: usize = 2 + BLOCK;
    let source = &source[index * BYTES..][..BYTES];
    (u16::from_le_bytes([source[0], source[1]]), std::array::from_fn(|i| source[2 + i].cast_signed()))
}

/// Q4_0의 `index`번째 묶음에서 fp16 배율과 0~15인 값 32개를 읽는다.
fn read_q4(source: &[u8], index: usize) -> (u16, [i8; BLOCK]) {
    let source = &source[index * BLOCK_Q4..][..BLOCK_Q4];
    let digits = std::array::from_fn(|i| (source[2 + i % 16] >> (i / 16 * 4) & 15).cast_signed());
    (u16::from_le_bytes([source[0], source[1]]), digits)
}

/// Q4_K의 값 256개에서 `block`번째 32개의 배율, 최솟값, 0~15인 값을 읽는다.
///
/// 배율과 최솟값은 6비트다. 앞의 4개는 `packed[0..4]`와 `packed[4..8]`의 아래 6비트에 있고, 뒤의 4개는 아래 4비트가
/// `packed[8..12]`에, 위 2비트가 앞의 바이트의 남는 자리에 있다.
fn read_q4k(source: &[u8], block: usize) -> (f32, f32, [i8; BLOCK]) {
    let half = |at: usize| f16_to_f32(u16::from_le_bytes([source[at], source[at + 1]]));
    let (packed, digits) = source[4..].split_at(12);
    let (scale, least) = if block < 4 {
        (packed[block] & 63, packed[block + 4] & 63)
    } else {
        let low = packed[block + 4];
        (low & 15 | packed[block - 4] >> 6 << 4, low >> 4 | packed[block] >> 6 << 4)
    };
    let digits = &digits[block / 2 * BLOCK..][..BLOCK];
    let shift = block % 2 * 4;
    (
        half(0) * f32::from(scale),
        -(half(2) * f32::from(least)),
        std::array::from_fn(|i| (digits[i] >> shift & 15).cast_signed()),
    )
}

/// 행 하나를 양자화해, 행 `lanes`개를 번갈아 놓는 자리의 `lane`번째에 적는다. 모자라는 값은 0으로 본다.
///
/// # Safety
/// `to`에서 행 `lanes`개의 자리를 쓸 수 있어야 한다.
pub(super) unsafe fn quantize(
    cpu: &Cpu,
    packing: Packing,
    x: &[f32],
    blocks: usize,
    to: *mut u8,
    lane: usize,
    lanes: usize,
) {
    let (whole, rest) = x.as_chunks::<BLOCK>();
    let step = packing.row_block() * lanes;
    let start = packing.head() * lanes + lane * 8;
    let write = |block: usize, count: usize, x: *const f32| {
        // SAFETY: `block + count`는 `blocks`를 넘지 않는다.
        unsafe {
            let at = to.add(block * step);
            (cpu.quantize)(count, x, at.add(lane * 4), at.add(start), lanes * 8, step);
        }
    };
    write(0, whole.len(), x.as_ptr());
    let mut last = [0f32; BLOCK];
    last[..rest.len()].copy_from_slice(rest);
    for block in whole.len()..blocks {
        write(block, 1, last.as_ptr());
    }
    if packing != Packing::Q8 {
        let by = if packing == Packing::S4 { -8.0 } else { 1.0 };
        for block in 0..blocks {
            // SAFETY: 위에서 적은 자리를 읽고, 배율 다음의 자리에 쓴다.
            unsafe {
                let at = to.add(block * step);
                let sum: i32 = (0..4)
                    .map(|group| at.add(start + group * lanes * 8).cast::<[i8; 8]>().read())
                    .map(|values| values.iter().map(|value| i32::from(*value)).sum::<i32>())
                    .sum();
                let scale = at.add(lane * 4).cast::<f32>().read_unaligned();
                at.add((lanes + lane) * 4).cast::<f32>().write_unaligned(sum as f32 * scale * by);
            }
        }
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
            assert_same_bits(&matrix, n, &mut random);
        }
    }

    #[test]
    fn every_cpu_gives_the_same_bits_for_four_bit_weights() {
        let mut random = Random(4);
        // block의 수가 1, 2, 3, 홀수, 짝수일 때 커널이 다른 길로 간다. 형식은 입력이 256의 배수가 아니어도 된다.
        for (rows, cols, n) in
            [(1, 1, 1), (8, 32, 4), (7, 64, 3), (9, 96, 5), (20, 100, 9), (64, 256, 1), (33, 768, 11), (16, 1024, 300)]
        {
            let mut data = Aligned(vec![0; Packing::Q4.size(rows, cols) / 16]);
            for block in data.bytes().as_chunks_mut::<{ Packing::Q4.block() }>().0 {
                for (index, half) in block[..32].as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let sign = if index < PANEL { 0 } else { 0x8000 };
                    *half = (sign | (0x1000 + (random.next() % 0x1000) as u16)).to_le_bytes();
                }
                block[32..].iter_mut().for_each(|byte| *byte = random.next() as u8);
            }
            let matrix = Matrix::from_bytes(Packing::Q4, rows, cols, Arc::new(data), 0).unwrap();
            assert_same_bits(&matrix, n, &mut random);

            // 최솟값이 없는 배치는 최솟값이 배율의 -8배인 것과 비트까지 같다.
            let (mut with, mut without) =
                [Packing::Q4, Packing::S4].map(|packing| Aligned(vec![0; packing.size(rows, cols) / 16])).into();
            let blocks = without.bytes().as_chunks_mut::<{ Packing::S4.block() }>().0;
            for (with, without) in with.bytes().as_chunks_mut::<{ Packing::Q4.block() }>().0.iter_mut().zip(blocks) {
                without.iter_mut().for_each(|byte| *byte = random.next() as u8);
                for (index, half) in without[..16].as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    *half =
                        ((random.next() as u16 & 0x8000) | (0x1000 + (random.next() % 0x1000) as u16)).to_le_bytes();
                    with[index * 2..][..2].copy_from_slice(half);
                    let least = -8.0 * f16_to_f32(u16::from_le_bytes(*half));
                    with[16 + index * 2..][..2].copy_from_slice(&f32_to_f16(least).to_le_bytes());
                }
                with[32..].copy_from_slice(&without[16..]);
            }
            let with = Matrix::from_bytes(Packing::Q4, rows, cols, Arc::new(with), 0).unwrap();
            let without = Matrix::from_bytes(Packing::S4, rows, cols, Arc::new(without), 0).unwrap();
            assert_same_bits(&without, n, &mut random);
            let mut x: Vec<f32> = (0..n * cols).map(|_| random.normal()).collect();
            let bits = |matrix: &Matrix, x: &mut [f32]| -> Vec<u32> {
                multiply(cpu(), matrix, 2, x, n).into_iter().map(f32::to_bits).collect()
            };
            assert_eq!(bits(&with, &mut x), bits(&without, &mut x));
        }
    }

    /// 무작위 Q4_K 가중치. 값을 푸는 계산은 ggml의 `dequantize_row_q4_K`와 같은 정의를 따로 쓴 것이다.
    fn q4k(rows: usize, cols: usize, random: &mut Random) -> (Vec<u8>, Vec<f32>) {
        let (mut bytes, mut values) = (Vec::new(), Vec::new());
        for _ in 0..rows * cols / SUPER {
            let scales: [u8; 8] = std::array::from_fn(|_| random.next() as u8 & 63);
            let leasts: [u8; 8] = std::array::from_fn(|_| random.next() as u8 & 63);
            let digits: [u8; SUPER] = std::array::from_fn(|_| random.next() as u8 & 15);
            bytes.extend(f32_to_f16(1e-3).to_le_bytes());
            bytes.extend(f32_to_f16(7e-3).to_le_bytes());
            for part in [&scales, &leasts] {
                bytes.extend((0..4).map(|i| part[i] | part[i + 4] >> 4 << 6));
            }
            bytes.extend((4..8).map(|i| scales[i] & 15 | leasts[i] << 4));
            for part in digits.as_chunks::<64>().0 {
                bytes.extend((0..32).map(|i| part[i] | part[i + 32] << 4));
            }
            let (scale, least) = (f16_to_f32(f32_to_f16(1e-3)), f16_to_f32(f32_to_f16(7e-3)));
            values.extend(digits.iter().enumerate().map(|(i, digit)| {
                scale * f32::from(scales[i / 32]) * f32::from(*digit) - least * f32::from(leasts[i / 32])
            }));
        }
        (bytes, values)
    }

    #[test]
    fn four_bit_weights_keep_their_values() {
        let mut random = Random(5);
        let (rows, cols, n) = (19, 512, 6);
        let (bytes, values) = q4k(rows, cols, &mut random);
        let four = Matrix::pack(&mut Pool::new(2), cols, &[(rows, Source::Q4K(&bytes))]).unwrap();
        assert_eq!((four.packing(), four.bytes().len()), (Packing::Q4, 24 * 16 * 20));
        // 8비트 원본과 묶으면 8비트로 놓인다.
        let mixed = [(rows, Source::Q4K(&bytes)), (rows, Source::F32(&values))];
        let eight = Matrix::pack(&mut Pool::new(2), cols, &mixed).unwrap();
        assert_eq!(eight.packing(), Packing::Q8);
        let mut row = vec![0f32; cols];
        for index in 0..rows {
            for (matrix, limit) in [(&four, 5e-4), (&eight, 4e-3)] {
                matrix.row(index, &mut row);
                for (a, b) in row.iter().zip(&values[index * cols..]) {
                    assert!((a - b).abs() < limit, "{a} {b}");
                }
            }
        }
        let mut x: Vec<f32> = (0..n * cols).map(|_| random.normal()).collect();
        let out = multiply(cpu(), &four, 2, &mut x, n);
        for (i, value) in out.iter().enumerate() {
            let (x, w) = (&x[i / rows * cols..][..cols], &values[i % rows * cols..][..cols]);
            let exact: f32 = x.iter().zip(w).map(|(x, w)| x * w).sum();
            assert!((value - exact).abs() < 0.1, "{value} {exact}");
        }
    }

    #[test]
    fn q4_0_weights_are_kept_exactly() {
        let mut random = Random(6);
        let (rows, cols) = (11, 96);
        let mut bytes = vec![0u8; rows * cols / BLOCK * BLOCK_Q4];
        for block in bytes.as_chunks_mut::<BLOCK_Q4>().0 {
            block.iter_mut().for_each(|byte| *byte = random.next() as u8);
            // 배율은 음수일 수도 있다.
            let sign = (random.next() as u16 & 1) << 15;
            block[..2].copy_from_slice(&(sign | (0x1000 + (random.next() % 0x1000) as u16)).to_le_bytes());
        }
        let matrix = Matrix::pack(&mut Pool::new(2), cols, &[(rows, Source::Q4_0(&bytes))]).unwrap();
        assert_eq!(matrix.packing(), Packing::S4);
        let mut row = vec![0f32; cols];
        for (index, bytes) in bytes.chunks(cols / BLOCK * BLOCK_Q4).enumerate() {
            matrix.row(index, &mut row);
            for (values, block) in row.as_chunks::<BLOCK>().0.iter().zip(bytes.as_chunks::<BLOCK_Q4>().0) {
                let scale = f16_to_f32(u16::from_le_bytes([block[0], block[1]]));
                for (i, value) in values.iter().enumerate() {
                    let byte = block[2 + i % 16];
                    let digit = if i < 16 { byte & 15 } else { byte >> 4 };
                    assert_eq!(*value, scale * (f32::from(digit) - 8.0));
                }
            }
        }
    }

    #[test]
    fn five_and_six_bit_weights_are_packed_like_their_values() {
        let mut random = Random(7);
        let (rows, cols) = (9, 512);
        for size in [unpack::Q5K, unpack::Q6K] {
            let mut bytes: Vec<u8> = (0..rows * cols / SUPER * size).map(|_| random.next() as u8).collect();
            for block in bytes.chunks_mut(size) {
                let at = if size == unpack::Q5K { 0 } else { 208 };
                block[at..at + 2].copy_from_slice(&0x1234u16.to_le_bytes());
                if size == unpack::Q5K {
                    block[2..4].copy_from_slice(&0x1678u16.to_le_bytes());
                }
            }
            let read = if size == unpack::Q5K { five_bits } else { six_bits };
            let values: Vec<f32> =
                bytes.chunks(size).flat_map(|block| (0..8).flat_map(move |index| read(block, index))).collect();
            let source = if size == unpack::Q5K { Source::Q5K(&bytes) } else { Source::Q6K(&bytes) };
            let pack = |source| Matrix::pack(&mut Pool::new(2), cols, &[(rows, source)]).unwrap();
            assert_eq!(pack(source).bytes(), pack(Source::F32(&values)).bytes());
        }
    }

    /// 6비트로 반올림한 값에서 원래의 4비트 눈금을 되찾는다.
    #[test]
    fn weights_on_a_four_bit_grid_are_found_again() {
        let mut random = Random(8);
        let (rows, cols) = (24, 256);
        let (mut exact, mut rounded) = (Vec::new(), Vec::new());
        for index in 0..rows * cols / BLOCK {
            // 크기가 가장 큰 digit은 8이나 7이다. 배율은 음수일 수도 있고, 모두 0인 묶음도 있다.
            let largest = 7 + index as i32 % 2;
            let mut digits: [i32; BLOCK] = std::array::from_fn(|_| (random.next() % 15) as i32 - 7);
            digits[random.next() as usize % BLOCK] = -largest;
            let scale = [0.013, -0.0021, 0.4, 0.0][index % 4];
            let values = digits.map(|digit| digit as f32 * scale);
            exact.extend(values);
            for part in values.as_chunks::<16>().0 {
                let step = part.iter().fold(0f32, |max, value| max.max(value.abs())) / 31.0;
                rounded.extend(part.map(|value| if step > 0.0 { (value / step).round() * step } else { 0.0 }));
            }
        }
        let matrix = Matrix::pack_as(Packing::S4, &mut Pool::new(2), cols, &[(rows, Source::F32(&rounded))]).unwrap();
        assert_eq!((matrix.packing(), matrix.bytes().len()), (Packing::S4, rows * cols / 32 * 18));
        let mut row = vec![0f32; cols];
        for index in 0..rows {
            matrix.row(index, &mut row);
            for (block, (own, exact)) in row.chunks(BLOCK).zip(exact[index * cols..].chunks(BLOCK)).enumerate() {
                let largest = exact.iter().fold(0f32, |max, value| max.max(value.abs()));
                for (a, b) in own.iter().zip(exact) {
                    assert!((a - b).abs() <= 0.01 * largest, "{index} {block}: {a} {b}");
                }
            }
        }
    }

    /// 모든 구현과 스레드 수에서 결과가 기준 구현과 비트까지 같은지 확인한다. 입력에는 0과 아주 크고 작은 값을 섞는다.
    fn assert_same_bits(matrix: &Matrix, n: usize, random: &mut Random) {
        {
            let (rows, cols) = (matrix.rows(), matrix.cols());
            let mut x: Vec<f32> = (0..n * cols).map(|_| random.normal()).collect();
            for (index, x) in x.chunks_mut(BLOCK).enumerate() {
                let by = [1.0, 0.0, 1e-35, 1e20, 1e-3][index % 5];
                x.iter_mut().for_each(|x| *x *= by);
            }
            let expected = multiply(&SCALAR, matrix, 1, &mut x, n);
            for cpu in available() {
                for threads in [1, 3, 8] {
                    let out = multiply(cpu, matrix, threads, &mut x, n);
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
        let loaded = Matrix::from_bytes(Packing::Q8, 10, cols, file.clone(), 16).unwrap();
        let mut row = vec![0f32; cols];
        for index in 0..10 {
            loaded.row(index, &mut row);
            for (a, b) in row.iter().zip(&floats[index % 5 * cols..]) {
                assert!((a - b).abs() < 0.02, "{a} {b}");
            }
        }
        assert!(Matrix::from_bytes(Packing::Q8, 10, cols, file.clone(), 8).is_err());
        assert!(Matrix::from_bytes(Packing::Q8, 10, cols, file.clone(), 32).is_err());
        assert!(Matrix::from_bytes(Packing::Q8, 10, cols, file, usize::MAX).is_err());
        assert!(Matrix::pack(&mut Pool::new(1), cols, &[(6, Source::F32(&floats))]).is_err());
    }
}
