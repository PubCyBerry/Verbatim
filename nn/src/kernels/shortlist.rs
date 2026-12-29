//! 점수가 가장 높은 출력 하나를 찾는다. 점수를 모두 정확히 구하지 않아 메모리를 절반쯤만 읽는다.
//!
//! 가중치를 4비트로 줄인 행렬을 먼저 곱해 대략의 점수를 구한다. 줄이면서 버린 값의 크기를 행마다 알고 있으므로, 원래의 점수가 대략의 점수에서 얼마나
//! 멀리 있을 수 있는지 안다. 가장 높을 수 있는 출력만 원래의 행렬로 다시 계산한다. 토큰 embedding처럼 출력이 아주 많고 그 가운데 하나만 필요할 때
//! 쓴다.

use super::{
    Matrix, Pool, Shared, Worker,
    cpu::{Cpu, cpu},
    matrix::quantize,
    packed::{BLOCK, PANEL, Packing},
};

/// 함께 살피는 출력의 수.
const PART: usize = 8192;
/// 버린 값의 크기로 구한 오차의 한계에 곱하는 값.
///
/// 1.0이면 언제나 같은 출력을 고르지만 panel의 3분의 1을 다시 봐야 한다. 버린 값은 방향이 고르게 흩어져 있어 실제 오차는 한계보다 훨씬 작다.
/// Raon-1 nano에 한국어, 영어, 일본어, 숫자가 많은 글을 넣고 잰 오차는 표준편차가 한계의 0.025배(입력의 크기의 제곱근분의 1)이고, 가장 큰
/// 것이 0.153배였다. 0.25배는 표준편차의 열 배다. 가장 높은 점수를 놓치려면 두 출력의 오차가 함께 이만큼 벌어져야 하므로 수학으로 보장하지는
/// 못해도 일어나기 어렵고, 잰 글에서는 고른 토큰이 모두 같았다. 가중치나 줄이는 방법을 바꾸면 다시 잰다.
const SURE: f32 = 0.25;
/// 양자화한 입력에서 block 하나의 바이트: f32 배율과 값.
const INPUT: usize = 4 + BLOCK;

pub struct Shortlist {
    /// 4비트로 줄인 가중치.
    rough: Matrix,
    /// 행마다 버린 값의 크기. 계산하면서 생기는 반올림 오차도 넣었다.
    errors: Vec<f32>,
}

impl Shortlist {
    /// 앞서 [`new`](Self::new)로 만든 것의 두 부분.
    pub fn from_parts(rough: Matrix, errors: Vec<f32>) -> Self {
        assert_eq!((rough.packing(), rough.rows()), (Packing::S4, errors.len()));
        Self { rough, errors }
    }

    /// 행마다 버린 값의 크기.
    pub fn errors(&self) -> &[f32] {
        &self.errors
    }

    pub fn rough(&self) -> &Matrix {
        &self.rough
    }

    /// 8비트로 놓은 `exact`를 4비트로 줄이고, 행마다 버린 값의 크기를 잰다.
    pub fn new(pool: &mut Pool, exact: &Matrix) -> Self {
        let rough = exact.to_four_bits(pool);
        let (rows, cols) = (exact.rows(), exact.cols());
        assert_eq!(exact.packing(), Packing::Q8);
        // 출력의 번호를 f32로도 적는다.
        assert!(rows < 1 << 24);
        let mut errors = vec![0f32; rows];
        let out = Shared::new(&mut errors);
        pool.run(&|worker| {
            let (mut whole, mut kept) = (vec![0f32; cols], vec![0f32; cols]);
            for row in worker.chunks(rows, 64).flatten() {
                exact.row(row, &mut whole);
                rough.row(row, &mut kept);
                let square = |x: f32| f64::from(x) * f64::from(x);
                let lost: f64 = whole.iter().zip(&kept).map(|(whole, kept)| square(whole - kept)).sum();
                let sum: f64 = whole.iter().map(|x| square(*x)).sum();
                // 점수를 f32로 더할 때의 오차는 (가중치의 크기) × (입력의 크기)의 1만분의 1보다 훨씬 작다.
                let error = 1.0001 * lost.sqrt() + 1e-4 * (sum.sqrt() + lost.sqrt());
                // SAFETY: 행마다 자기 자리에만 쓴다.
                let slot = unsafe { out.get_mut(row..row + 1) };
                slot[0] = error as f32;
            }
        });
        Self { rough, errors }
    }

    pub fn bytes(&self) -> usize {
        self.rough.bytes().len() + size_of_val(&self.errors[..])
    }

    /// 입력 `n`행에 필요한 작업 공간의 f32와 바이트 수.
    pub fn scratch(&self, n: usize) -> (usize, usize) {
        let (rows, blocks) = (self.rough.rows(), self.rough.cols().div_ceil(BLOCK));
        (n * (rows + 1 + 3 * rows.div_ceil(PART)), self.rough.scratch(n) + n * blocks * INPUT)
    }

    /// 입력 `n`행마다, `exact`를 곱한 값이 가장 큰 출력의 번호를 쓴다. 같은 값이면 앞의 것이다.
    ///
    /// # Safety
    /// [`Matrix::mul`]과 같다. `scores`와 `scratch`는 [`scratch`](Self::scratch)만큼 있어야 하고, `exact`는 줄이기 전의 행렬이다.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn best(
        &self,
        worker: &Worker,
        exact: &Matrix,
        x: Shared<f32>,
        n: usize,
        best: Shared<u32>,
        scores: Shared<f32>,
        scratch: Shared<u8>,
    ) {
        // SAFETY: 부르는 쪽이 보장한다.
        unsafe { self.best_on(cpu(), worker, exact, x, n, best, scores, scratch) };
    }

    /// # Safety
    /// [`best`](Self::best)와 같고, `cpu`가 이 기기에서 실행할 수 있는 것이어야 한다.
    #[allow(clippy::too_many_arguments)]
    unsafe fn best_on(
        &self,
        cpu: &Cpu,
        worker: &Worker,
        exact: &Matrix,
        x: Shared<f32>,
        n: usize,
        best: Shared<u32>,
        scores: Shared<f32>,
        scratch: Shared<u8>,
    ) {
        let (rows, cols) = (exact.rows(), exact.cols());
        assert_eq!((rows, cols, exact.packing()), (self.rough.rows(), self.rough.cols(), Packing::Q8));
        let (blocks, parts, errors) = (cols.div_ceil(BLOCK), rows.div_ceil(PART), &self.errors[..]);
        let (input_bytes, panel_bytes) = (blocks * INPUT, blocks * Packing::Q8.block());
        let part_of = |part: usize| part * PART..rows.min((part + 1) * PART);
        // SAFETY: 나눈 부분은 겹치지 않는다. 행이나 (행, part)마다 쓰는 자리가 다르고, 앞 단계에서 쓴 값만 읽는다.
        unsafe {
            let (sizes, rest) = (scores.part(n * rows..n * rows + n), n * rows + n);
            let [lows, highs, places] =
                [0, 1, 2].map(|k| scores.part(rest + k * n * parts..rest + (k + 1) * n * parts));
            let inputs = scratch.part(self.rough.scratch(n)..self.rough.scratch(n) + n * input_bytes);
            for row in worker.chunks(n, 1).flatten() {
                let to = inputs.get_mut(row * input_bytes..(row + 1) * input_bytes);
                quantize(cpu, Packing::Q8, x.get(row * cols..(row + 1) * cols), blocks, to.as_mut_ptr(), 0, 1);
                sizes.get_mut(row..row + 1)[0] = SURE * size(to);
            }
            worker.barrier();
            self.rough.mul_on(cpu, worker, x, n, scores, scratch);

            for task in worker.chunks(n * parts, 1).flatten() {
                let (row, part) = (task / parts, part_of(task % parts));
                let size = sizes.get(row..row + 1)[0];
                let rough = scores.get(row * rows + part.start..row * rows + part.end);
                lows.get_mut(task..task + 1)[0] = lowest(rough, &errors[part], size);
            }
            worker.barrier();

            for task in worker.chunks(n * parts, 1).flatten() {
                let (row, part) = (task / parts, part_of(task % parts));
                let size = sizes.get(row..row + 1)[0];
                let low = lows.get(row * parts..(row + 1) * parts).iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let rough = scores.get(row * rows + part.start..row * rows + part.end);
                let input = inputs.get(row * input_bytes..(row + 1) * input_bytes);
                let mut found = (f32::NEG_INFINITY, part.start);
                for (index, (rough, errors)) in rough.chunks(PANEL).zip(errors[part.clone()].chunks(PANEL)).enumerate()
                {
                    if !rough.iter().zip(errors).any(|(rough, error)| rough + error * size >= low) {
                        continue;
                    }
                    let first = part.start + index * PANEL;
                    let panel = &exact.bytes()[first / PANEL * panel_bytes..][..panel_bytes];
                    let mut values = [0f32; PANEL];
                    (cpu.mul1)(blocks, panel.as_ptr(), input.as_ptr(), values.as_mut_ptr());
                    for (lane, &value) in values.iter().take(rough.len()).enumerate() {
                        if value > found.0 {
                            found = (value, first + lane);
                        }
                    }
                }
                highs.get_mut(task..task + 1)[0] = found.0;
                places.get_mut(task..task + 1)[0] = found.1 as f32;
            }
            worker.barrier();

            for row in worker.chunks(n, 1).flatten() {
                let tasks = row * parts..(row + 1) * parts;
                let found = highs.get(tasks.clone()).iter().zip(places.get(tasks));
                let first = (&f32::NEG_INFINITY, &0.0);
                let highest = found.fold(first, |best, next| if next.0 > best.0 { next } else { best });
                best.get_mut(row..row + 1)[0] = *highest.1 as u32;
            }
        }
        worker.barrier();
    }
}

/// 원래의 점수가 가질 수 있는 가장 작은 값 가운데 가장 큰 것.
fn lowest(rough: &[f32], errors: &[f32], size: f32) -> f32 {
    let mut lanes = [f32::NEG_INFINITY; 16];
    let (whole, rest) = rough.as_chunks::<16>();
    let (whole_errors, rest_errors) = errors.as_chunks::<16>();
    for (rough, errors) in whole.iter().zip(whole_errors) {
        lanes.iter_mut().zip(rough).zip(errors).for_each(|((max, rough), error)| *max = max.max(rough - error * size));
    }
    let rest = rest.iter().zip(rest_errors).map(|(rough, error)| rough - error * size);
    lanes.into_iter().chain(rest).fold(f32::NEG_INFINITY, f32::max)
}

/// 양자화한 입력 한 행의 크기(제곱합의 제곱근). 조금 크게 잡는다.
fn size(input: &[u8]) -> f32 {
    let mut sum = 0f64;
    for block in input.as_chunks::<INPUT>().0 {
        let scale = f64::from(f32::from_le_bytes([block[0], block[1], block[2], block[3]]));
        let squares: i32 = block[4..].iter().map(|value| i32::from(value.cast_signed()).pow(2)).sum();
        sum += scale * scale * f64::from(squares);
    }
    (sum.sqrt() * 1.000_001) as f32
}

#[cfg(test)]
mod tests {
    use super::{
        super::{Source, cpu::available, vec::argmax, vec::tests::Random},
        *,
    };

    /// 모두 곱해 찾은 것과 같은 번호를 찾는지 확인한다.
    fn check(rows: usize, cols: usize, n: usize, weights: &[f32], x: &mut [f32]) {
        let mut pool = Pool::new(3);
        let exact = Matrix::pack(&mut pool, cols, &[(rows, Source::F32(weights))]).unwrap();
        let list = Shortlist::new(&mut pool, &exact);
        let (floats, bytes) = list.scratch(n);
        let (mut all, mut scratch) = (vec![0f32; n * rows], vec![0u8; bytes.max(exact.scratch(n))]);
        let mut scores = vec![0f32; floats];
        let x = Shared::new(x);
        let (out, shared) = (Shared::new(&mut all), Shared::new(&mut scratch));
        // SAFETY: 배열은 이 호출에서만 쓴다.
        pool.run(&|worker| unsafe { exact.mul(worker, x, n, out, shared) });
        let expected: Vec<u32> = all.chunks(rows).map(|scores| argmax(scores) as u32).collect();
        for cpu in available() {
            for threads in [1, 4] {
                let mut best = vec![u32::MAX; n];
                let (best_out, scores, scratch) =
                    (Shared::new(&mut best), Shared::new(&mut scores), Shared::new(&mut scratch));
                // SAFETY: 위와 같다.
                Pool::new(threads).run(&|worker| unsafe {
                    list.best_on(cpu, worker, &exact, x, n, best_out, scores, scratch);
                });
                assert_eq!(best, expected, "{} {rows}x{cols}x{n}", cpu.name);
            }
        }
    }

    #[test]
    fn the_best_output_is_the_same_as_with_every_score() {
        let mut random = Random(11);
        for (rows, cols, n) in [(1, 32, 1), (20_003, 64, 5), (8192, 96, 2), (9000, 40, 16)] {
            let weights: Vec<f32> = (0..rows * cols).map(|_| random.normal()).collect();
            let mut x: Vec<f32> = (0..n * cols).map(|_| random.normal()).collect();
            check(rows, cols, n, &weights, &mut x);
            // 가장 높은 출력이 뚜렷한 입력.
            for (index, x) in x.chunks_mut(cols).enumerate() {
                let row = index * 7919 % rows;
                x.iter_mut().zip(&weights[row * cols..]).for_each(|(x, weight)| *x = weight + *x * 0.3);
            }
            check(rows, cols, n, &weights, &mut x);
        }
    }

    #[test]
    fn equal_scores_and_empty_inputs_choose_the_first() {
        let (rows, cols) = (10_000, 32);
        let mut random = Random(12);
        let row: Vec<f32> = (0..cols).map(|_| random.normal()).collect();
        // 모든 행이 같거나, 입력이 0이거나, 가중치가 0이다.
        check(rows, cols, 2, &row.repeat(rows), &mut [&row[..], &[0.0; 32]].concat());
        check(rows, cols, 1, &vec![0.0; rows * cols], &mut row.clone());
    }
}
