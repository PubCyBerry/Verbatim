//! 모델의 계산을 GPU에 맡기는 방법.
//!
//! 모델의 코드는 [`Gpu`]만 부른다. API마다 다른 구현은 하위 모듈에 하나씩 두고, 지금은 Direct3D 12(`d3d12.rs`)만 있다.
//! 고른 까닭은 `docs/decisions/0024-run-models-on-windows-gpus.md`에 있다.
//!
//! 계산은 CPU와 같은 방법으로 하지만 부동소수점의 반올림이 장치마다 달라 결과가 비트까지 같지는 않다.
//!
//! CPU와 GPU를 오가는 시간이 행렬 하나를 곱하는 시간보다 길다. 이어지는 계산은 결과를 읽지 않고 모두 GPU에 맡긴다.

#[cfg(windows)]
mod d3d12;
mod matrix;

#[cfg(windows)]
pub use d3d12::{Adapter, D3d12, adapters};
pub use matrix::{Inputs, Matrix};

use crate::Result;

/// 장치에 맡길 수 있는 계산. HLSL은 `shaders/`에 있다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shader {
    /// 입력을 32개마다 배율 하나로 양자화한다.
    Quantize,
    /// 8비트 가중치에 입력 여러 행을 곱한다.
    Many8,
    /// 4비트 가중치에 입력 여러 행을 곱한다.
    Many4,
    /// 8비트 가중치에 입력 몇 행을 곱한다.
    Few8,
    /// 4비트 가중치에 입력 몇 행을 곱한다.
    Few4,
}

/// 계산 하나에 넘길 수 있는 숫자의 수.
pub const NUMBERS: usize = 8;
/// 계산 하나가 읽는 버퍼와 쓰는 버퍼의 수.
pub const READS: usize = 4;
pub const WRITES: usize = 2;

/// GPU 하나.
///
/// 맡긴 일은 맡긴 순서대로 한 것과 같은 결과를 낸다. [`read`](Self::read)만 끝나기를 기다린다.
///
/// 오류가 한 번 나면 장치를 다시 쓸 수 없다. 부르는 쪽은 장치를 버리고 CPU로 실행한다.
pub trait Gpu {
    /// 장치에 있는 메모리. 버려도 맡긴 일이 끝날 때까지는 남아 있다.
    type Buffer;

    fn name(&self) -> &str;

    /// 다른 프로그램을 느리게 하지 않고 더 쓸 수 있는 메모리의 바이트 수.
    fn room(&self) -> Result<u64>;

    /// 버퍼를 만든다. 처음 값은 정해져 있지 않다.
    fn buffer(&mut self, bytes: usize) -> Result<Self::Buffer>;

    fn len(&self, buffer: &Self::Buffer) -> usize;

    /// `data`를 버퍼의 `at`바이트부터 적는다.
    fn upload(&mut self, to: &Self::Buffer, at: usize, data: &[u8]) -> Result<()>;

    /// thread group을 `groups[0]` × `groups[1]`개 실행한다. 계산 하나가 오래 걸리면 화면이 멈추고 Windows가 GPU를 다시
    /// 시작하므로, 부르는 쪽이 큰 계산을 나눈다. shader는 버퍼의 크기를 확인하지 않으므로 그것도 부르는 쪽이 한다.
    fn run(
        &mut self,
        shader: Shader,
        numbers: &[u32],
        reads: &[&Self::Buffer],
        writes: &[&Self::Buffer],
        groups: [u32; 2],
    ) -> Result<()>;

    /// 앞서 맡긴 일이 모두 끝나기를 기다려 버퍼의 `at`바이트부터 읽는다.
    fn read(&mut self, from: &Self::Buffer, at: usize, to: &mut [u8]) -> Result<()>;
}
