//! 모델이 부르는 계산의 전부. CPU마다 다른 구현은 이 모듈 안에만 둔다.
//!
//! 실행 방식: [`Pool::run`]에 넘긴 함수를 모든 스레드가 처음부터 끝까지 함께 실행하고, 계산이 끝날 때마다
//! [`Worker::barrier`]에서 그 계산이 끝나기를 기다린다. 계산마다 스레드를 깨우지 않으므로 짧은 계산이 많은 decoder에
//! 맞는다. 여러 스레드가 함께 쓰는 값은 [`Worker::chunks`]로 받은 조각 안에서만 읽고 쓴다.
//!
//! 지켜야 할 것: [`Matrix::mul`]의 출력 한 행은 입력 한 행에만 달려 있고, 함께 넘긴 행의 수와 스레드 수가 달라도
//! 비트까지 같다. 추측 해독은 토큰 여러 개를 한 번에 실행한 결과가 하나씩 실행한 결과와 같다는 것에 기댄다.
//!
//! 안쪽 반복문은 arm64에서 어셈블리(`arm64.rs`), x86_64에서 AVX2(`x86.rs`), 그 밖의 CPU에서 순수 Rust(`scalar.rs`)다.
//! 어느 것을 쓸지는 처음 계산할 때 한 번 고른다. 모든 구현은 부동소수점 연산의 순서가 같아 결과가 비트까지 같고,
//! 시험은 이 성질로 어셈블리를 `scalar.rs`와 비교한다.

#[cfg(all(target_arch = "aarch64", any(target_os = "android", target_os = "linux")))]
mod arm64;
#[cfg(target_arch = "x86_64")]
mod avx512;
mod cpu;
mod float;
mod heads;
mod matrix;
mod packed;
mod pool;
mod scalar;
mod shortlist;
pub mod vec;
#[cfg(target_arch = "x86_64")]
mod x86;

pub use cpu::{Cpu, cores, cpu};
pub use float::{Rhs, Rows, Shape, depthwise_conv1d, gemm, gemm_scratch};
pub use heads::{Attention, Heads, attention};
pub use matrix::{Matrix, Source};
pub(crate) use matrix::{read_block, regrid};
pub(crate) use packed::Lane;
pub use packed::{BLOCK, LAYOUT, Packing};
pub use pool::{Pool, Shared, Worker};
pub use shortlist::Shortlist;
