//! 실행하는 CPU에 맞는 커널의 표.

use std::sync::OnceLock;

/// 원소별 함수: 값 16개 묶음의 수, 입력, 출력. 입력과 출력이 같아도 된다.
pub(super) type Unary = unsafe extern "C" fn(usize, *const f32, *mut f32);

/// 커널의 표. 포인터를 받는 커널은 모두 정해진 크기만큼 읽고 쓰며 정렬을 요구하지 않는다.
pub struct Cpu {
    pub name: &'static str,

    /// 입력 행 하나를 양자화한다: block 수, 입력(block마다 f32 32개), 첫 배율의 자리, 첫 값의 자리, 8바이트 묶음의 간격,
    /// block의 간격. 간격을 받으므로 행 하나로도, 행 4개를 번갈아 놓는 형식으로도 쓴다.
    pub(super) quantize: unsafe extern "C" fn(usize, *const f32, *mut u8, *mut u8, usize, usize),
    /// panel 하나와 입력 행 하나의 곱: block 수, panel, 양자화한 행, 출력 8개.
    pub(super) mul1: unsafe extern "C" fn(usize, *const u8, *const u8, *mut f32),
    /// panel 하나와 입력 행 4개의 곱. 마지막 인자는 출력 행의 간격(바이트)이다. `smmla`가 없으면 이득이 없어 비워 둔다.
    pub(super) mul4: Option<unsafe extern "C" fn(usize, *const u8, *const u8, *mut f32, usize)>,

    /// `mul1`, `mul4`와 같고 가중치가 `q4x8`이다. 양자화한 입력의 배율 뒤에 block의 합(배율을 곱한 f32)이 더 있다.
    pub(super) mul1_q4: unsafe extern "C" fn(usize, *const u8, *const u8, *mut f32),
    pub(super) mul4_q4: Option<unsafe extern "C" fn(usize, *const u8, *const u8, *mut f32, usize)>,
    /// 위와 같고 가중치가 `s4x8`이다. 입력 block의 합에는 -8도 곱해져 있다.
    pub(super) mul1_s4: unsafe extern "C" fn(usize, *const u8, *const u8, *mut f32),
    pub(super) mul4_s4: Option<unsafe extern "C" fn(usize, *const u8, *const u8, *mut f32, usize)>,

    /// 행 4개와 벡터의 내적: 16개 묶음의 수, 첫 행, 행의 간격(바이트), 벡터, 출력 4개.
    pub(super) dot4: unsafe extern "C" fn(usize, *const f32, usize, *const f32, *mut f32),
    pub(super) dot4_f16: unsafe extern "C" fn(usize, *const u16, usize, *const f32, *mut f32),
    /// 행 4개의 가중합을 출력에 더한다: 8개 묶음의 수, 첫 행, 행의 간격(바이트), 가중치 4개, 출력.
    pub(super) axpy4: unsafe extern "C" fn(usize, *const f32, usize, *const f32, *mut f32),
    pub(super) axpy4_f16: unsafe extern "C" fn(usize, *const u16, usize, *const f32, *mut f32),
    /// 8 × 12 행렬곱을 출력에 더한다: 깊이, A(깊이마다 8개), B(깊이마다 12개), 출력, 출력 행의 간격(바이트).
    pub(super) gemm: unsafe extern "C" fn(usize, *const f32, *const f32, *mut f32, usize),
    /// 채널 32개의 depthwise 합성곱 한 시점: kernel 길이, 입력, 입력 시점의 간격(바이트), 가중치, 가중치의 간격, 출력.
    pub(super) depthwise: unsafe extern "C" fn(usize, *const f32, usize, *const f32, usize, *mut f32),

    pub(super) exp: Unary,
    pub(super) sigmoid: Unary,
    pub(super) silu: Unary,
    pub(super) tanh: Unary,
    pub(super) gelu: Unary,
    pub(super) gelu_tanh: Unary,
    /// `exp((x - max) * scale)`를 적고 합을 돌려준다: 값 16개 묶음의 수, 입력과 출력, max, scale.
    pub(super) exp_sum: unsafe extern "C" fn(usize, *mut f32, f32, f32) -> f32,
    /// 4개 묶음의 수, 입력, 출력.
    pub(super) f16_to_f32: unsafe extern "C" fn(usize, *const u16, *mut f32),
    pub(super) f32_to_f16: unsafe extern "C" fn(usize, *const f32, *mut u16),
}

/// 이 기기에서 쓰는 커널.
pub fn cpu() -> &'static Cpu {
    static CPU: OnceLock<&Cpu> = OnceLock::new();
    CPU.get_or_init(|| available()[0])
}

/// 이 기기에서 실행할 수 있는 구현. 빠른 것이 앞에 온다.
pub(super) fn available() -> Vec<&'static Cpu> {
    let mut all = Vec::new();
    #[cfg(all(target_arch = "aarch64", any(target_os = "android", target_os = "linux")))]
    {
        use std::arch::is_aarch64_feature_detected;
        if is_aarch64_feature_detected!("i8mm") && is_aarch64_feature_detected!("dotprod") {
            all.push(&super::arm64::I8MM);
        }
        if is_aarch64_feature_detected!("dotprod") {
            all.push(&super::arm64::DOTPROD);
        }
        all.push(&super::arm64::NEON);
    }
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx512f")
        && is_x86_feature_detected!("avx512bw")
        && is_x86_feature_detected!("avx512vl")
        && is_x86_feature_detected!("avx512dq")
        && is_x86_feature_detected!("avx512vnni")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("f16c")
    {
        all.push(&super::avx512::AVX512);
    }
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c") {
        all.push(&super::x86::AVX2);
    }
    all.push(&super::scalar::SCALAR);
    all
}

#[cfg(test)]
mod tests {
    #[test]
    fn list() {
        let names: Vec<_> = super::available().iter().map(|cpu| cpu.name).collect();
        println!("kernels on this CPU: {names:?}");
        assert_eq!(names.last(), Some(&"scalar"));
    }
}
