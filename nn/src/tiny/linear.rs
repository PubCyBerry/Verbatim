//! 정수나 f32로 저장된 가중치로 하는 행렬곱.

use super::file::File;
use crate::{
    Result,
    decoder::grow,
    kernels::{Matrix, Pool, Rhs, Rows, Shape, Shared, Worker, gemm, gemm_scratch, vec},
};

enum Weights {
    Digits(Matrix),
    /// `[rows][cols]`. 모델이 f32로 저장한 것은 양자화하지 않는다. 정수여도 커널의 형식으로 놓을 수 없는 작은 행렬은 여기에 둔다.
    Floats(Vec<f32>),
}

pub struct Linear {
    weights: Weights,
    bias: Vec<f32>,
    pub rows: usize,
    pub cols: usize,
}

/// 행렬곱의 작업 공간.
#[derive(Default)]
pub struct Scratch {
    pub bytes: Vec<u8>,
    pub floats: Vec<f32>,
}

impl Scratch {
    /// `linear`에 입력 `n`행을 곱할 수 있게 늘린다.
    pub fn fit(&mut self, linear: &Linear, n: usize) {
        match &linear.weights {
            Weights::Digits(matrix) => grow(&mut self.bytes, matrix.scratch(n)),
            Weights::Floats(_) => grow(&mut self.floats, gemm_scratch(linear.shape(n))),
        }
    }

    pub fn share(&mut self) -> Shares<'_> {
        Shares { bytes: Shared::new(&mut self.bytes), floats: Shared::new(&mut self.floats) }
    }
}

#[derive(Clone, Copy)]
pub struct Shares<'a> {
    pub bytes: Shared<'a, u8>,
    pub floats: Shared<'a, f32>,
}

impl Linear {
    /// `<name>.weight`와, `bias`이면 `<name>.bias`를 읽는다.
    pub fn load(file: &File, pool: &mut Pool, name: &str, rows: usize, cols: usize, bias: bool) -> Result<Self> {
        let weight = format!("{name}.weight");
        let bias = if bias { file.floats(&format!("{name}.bias"), rows, 1)? } else { Vec::new() };
        Self::of_tensor(file, pool, &weight, bias, rows, cols)
    }

    /// 이름이 `weight`인 텐서와 이미 읽은 bias로 만든다.
    pub fn of_tensor(
        file: &File,
        pool: &mut Pool,
        weight: &str,
        bias: Vec<f32>,
        rows: usize,
        cols: usize,
    ) -> Result<Self> {
        let weights = match file.is_packable(weight) {
            true => Weights::Digits(file.matrix(pool, weight, rows, cols, None)?),
            false => Weights::Floats(file.floats(weight, rows, cols)?),
        };
        Ok(Self { weights, bias, rows, cols })
    }

    pub fn of_matrix(matrix: Matrix, bias: Vec<f32>) -> Self {
        Self { rows: matrix.rows(), cols: matrix.cols(), weights: Weights::Digits(matrix), bias }
    }

    pub fn of_floats(weights: Vec<f32>, rows: usize, cols: usize) -> Self {
        assert_eq!(weights.len(), rows * cols);
        Self { weights: Weights::Floats(weights), bias: Vec::new(), rows, cols }
    }

    pub fn with_bias(self, bias: Vec<f32>) -> Self {
        assert!(bias.is_empty() || bias.len() == self.rows);
        Self { bias, ..self }
    }

    fn shape(&self, n: usize) -> Shape {
        Shape { m: n, n: self.rows, depth: self.cols }
    }

    /// 입력 `n`행(`x[n][cols]`)에 곱하고 bias를 더한 `out[n][rows]`를 쓴다. 모든 스레드가 같은 인자로 부르고, 돌아온 뒤에는
    /// `out`을 모두 읽을 수 있다.
    ///
    /// # Safety
    /// 부르는 동안 `x`에 쓰거나 `out`과 `scratch`를 쓰는 다른 코드가 없어야 한다.
    pub unsafe fn run(&self, worker: &Worker, x: Shared<f32>, n: usize, out: Shared<f32>, scratch: Shares) {
        // SAFETY: 부르는 쪽이 보장한다.
        unsafe {
            match &self.weights {
                Weights::Digits(matrix) => matrix.mul(worker, x, n, out, scratch.bytes),
                Weights::Floats(weights) => {
                    let a = Rows { data: x, step: self.cols };
                    let b = Rhs::Transposed(Rows { data: Shared::read_only(weights), step: self.cols });
                    gemm(worker, self.shape(n), a, b, out, self.rows, scratch.floats);
                }
            }
            if !self.bias.is_empty() {
                for row in worker.chunks(n, 8).flatten() {
                    vec::add(&self.bias, out.get_mut(row * self.rows..(row + 1) * self.rows));
                }
                worker.barrier();
            }
        }
    }

    /// 가중치의 바이트 수.
    pub fn size(&self) -> usize {
        match &self.weights {
            Weights::Digits(matrix) => matrix.bytes().len(),
            Weights::Floats(weights) => size_of_val(&weights[..]),
        }
    }
}
