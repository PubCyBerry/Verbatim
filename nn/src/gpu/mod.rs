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
mod decoder;
mod matrix;
pub mod ops;
#[cfg(windows)]
mod usage;

#[cfg(windows)]
pub use d3d12::{Adapter, D3d12, adapters, find, room, unfit};
pub use decoder::GpuDecoder;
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
    /// 행마다 제곱의 평균으로 정규화한다.
    Norm,
    /// 행의 두 절반 가운데 하나를 다른 하나로 조절한다.
    Gate,
    /// 원소마다 더하고 곱한다.
    Sum,
    /// query나 key, value를 head마다 나눈다.
    Heads,
    /// query 네 개씩 하는 attention.
    Attend4,
    /// query 하나씩 하는 attention. key를 더 많이 읽을 수 있다.
    Attend1,
    /// 시간 방향의 convolution.
    Taps,
    /// 시간과 주파수를 줄이는 convolution.
    Image,
    /// 주파수와 channel의 순서를 바꾼다.
    Flip,
    /// 층마다 따로 더할 값을 만든다.
    Side,
    /// 층마다 따로 더할 값을 골라 곱한다.
    Pick,
    /// 줄마다 가장 큰 값의 자리를 찾는다.
    Best,
}

#[cfg(windows)]
impl Shader {
    /// 계산의 수.
    const COUNT: usize = Self::Best as usize + 1;
}

/// 계산 하나에 넘길 수 있는 숫자의 수.
pub const NUMBERS: usize = 12;
/// 계산 하나가 읽는 버퍼와 쓰는 버퍼의 수.
pub const READS: usize = 4;
pub const WRITES: usize = 2;

/// GPU 하나.
///
/// 맡긴 일은 맡긴 순서대로 한 것과 같은 결과를 낸다. [`read`](Self::read)와 [`finish`](Self::finish)만 끝나기를 기다린다.
///
/// 오류가 한 번 나면 장치를 다시 쓸 수 없다. 부르는 쪽은 장치를 버리고 CPU로 실행한다.
pub trait Gpu {
    /// 장치에 있는 메모리. 버려도 맡긴 일이 끝날 때까지는 남아 있다.
    type Buffer;

    fn name(&self) -> &str;

    /// 이 프로그램이 붙잡고 있는 것으로 운영체제가 세는 그래픽 메모리의 바이트 수.
    fn held(&self) -> Result<u64>;

    /// 다른 프로그램을 느리게 하지 않고 더 쓸 수 있는 메모리의 바이트 수.
    fn room(&self) -> Result<u64>;

    /// 버퍼를 만든다. 처음 값은 정해져 있지 않다.
    fn buffer(&mut self, bytes: usize) -> Result<Self::Buffer>;

    /// 모델을 여는 동안만 [`fill`](Self::fill)로 채우고 그 뒤로는 읽기만 하는 버퍼를 만든다. 여러 개가 한 메모리를 나눠 쓰므로 빨리
    /// 만들어진다. [`finish`](Self::finish)를 부른 뒤에 만든 것은 앞의 것과 메모리를 나눠 쓰지 않는다.
    ///
    /// 이 메모리는 장치가 붙잡고 있다. 버퍼를 모두 버려도 그래픽 메모리는 돌아오지 않고, 장치를 버려야 돌아온다.
    fn weights(&mut self, bytes: usize) -> Result<Self::Buffer>;

    fn len(&self, buffer: &Self::Buffer) -> usize;

    /// 버퍼의 `at`바이트부터 `len`바이트를 `write`가 적은 값으로 채운다. `write`가 받는 메모리는 읽는 것이 느리므로 적기만 한다.
    fn fill(&mut self, to: &Self::Buffer, at: usize, len: usize, write: &mut dyn FnMut(&mut [u8])) -> Result<()>;

    /// `data`를 버퍼의 `at`바이트부터 적는다.
    fn upload(&mut self, to: &Self::Buffer, at: usize, data: &[u8]) -> Result<()> {
        self.fill(to, at, data.len(), &mut |space| space.copy_from_slice(data))
    }

    /// thread group을 `groups[0]` × `groups[1]`개 실행한다. 계산 하나가 오래 걸리면 화면이 멈추고 Windows가 GPU를 다시
    /// 시작하므로, 부르는 쪽이 큰 계산을 나눈다. shader는 버퍼의 크기를 확인하지 않으므로 그것도 부르는 쪽이 한다.
    ///
    /// `work`는 곱셈의 수로 어림한 계산의 크기다. 한 번에 넘기는 양을 이것으로 정한다.
    fn run(
        &mut self,
        shader: Shader,
        work: usize,
        numbers: &[u32],
        reads: &[&Self::Buffer],
        writes: &[&Self::Buffer],
        groups: [u32; 2],
    ) -> Result<()>;

    /// 모아 둔 일을 바로 GPU에 넘긴다. 부르지 않아도 일이 쌓이거나 결과를 읽을 때 넘긴다.
    fn flush(&mut self) -> Result<()>;

    /// 맡긴 일이 모두 끝나기를 기다리고, 그 일에 쓰던 메모리를 돌려준다.
    fn finish(&mut self) -> Result<()>;

    /// 한동안 쓰지 않을 때 부른다. 가중치를 그래픽 메모리에서 내보내 다른 프로그램이 쓰게 한다. 내용은 남고, 다음에 일을 맡기면 저절로
    /// 돌아온다.
    fn rest(&mut self) -> Result<()>;

    /// 곧 쓸 것을 알 때 부른다. [`rest`](Self::rest)로 내보낸 가중치를 미리 되돌린다.
    fn wake(&mut self) -> Result<()>;

    /// 앞서 맡긴 일이 모두 끝나기를 기다려 버퍼의 `at`바이트부터 읽는다.
    fn read(&mut self, from: &Self::Buffer, at: usize, to: &mut [u8]) -> Result<()>;
}
