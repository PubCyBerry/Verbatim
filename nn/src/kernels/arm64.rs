//! arm64 어셈블리 구현.
//!
//! S25(Snapdragon 8 Elite)에서 잰 값에 맞춰 썼다. 빠른 코어는 128비트 벡터 연산을 cycle마다 4개, 느린 코어는 2개 시작하고,
//! 지연은 두 코어가 같다: `smmla`, `sdot`, `fadd`, `scvtf`, `fcvtl` 3, `fmla`, `fmul` 4, `zip`, `addp`, 정수 연산 2 cycle.
//! 같은 명령어가 앞의 결과를 기다리지 않도록 서로 독립인 계산을 번갈아 놓는다. `mov`와 `ld1r`은 벡터 파이프를 쓰지 않아
//! `movi`와 `dup` 대신 쓴다.
//!
//! 레지스터 v8~v15의 아래 64비트는 부른 쪽의 것이다. 쓰는 커널만 저장하고 되돌린다.

use std::arch::global_asm;

use super::{
    cpu::Cpu,
    scalar::{CONSTANTS, Constants},
};

pub static NEON: Cpu = Cpu {
    name: "neon",
    quantize: nn_quantize,
    mul1: nn_mul1_neon,
    mul4: None,
    mul1_q4: nn_mul1_q4_neon,
    mul4_q4: None,
    mul1_s4: nn_mul1_s4_neon,
    mul4_s4: None,
    dot4: nn_dot4,
    dot4_f16: nn_dot4_f16,
    axpy4: nn_axpy4,
    axpy4_f16: nn_axpy4_f16,
    gemm: nn_gemm,
    depthwise: nn_depthwise,
    exp: nn_exp,
    sigmoid: nn_sigmoid,
    silu: nn_silu,
    tanh: nn_tanh,
    gelu: nn_gelu,
    gelu_tanh: nn_gelu_tanh,
    exp_sum: nn_exp_sum,
    f16_to_f32: nn_f16_to_f32,
    f32_to_f16: nn_f32_to_f16,
};

pub static DOTPROD: Cpu =
    Cpu { name: "dotprod", mul1: nn_mul1_dotprod, mul1_q4: nn_mul1_q4_dotprod, mul1_s4: nn_mul1_s4_dotprod, ..NEON };

pub static I8MM: Cpu = Cpu {
    name: "i8mm",
    mul4: Some(nn_mul4_i8mm),
    mul4_q4: Some(nn_mul4_q4_i8mm),
    mul4_s4: Some(nn_mul4_s4_i8mm),
    ..DOTPROD
};

/// 앞 block이 없을 때 4비트 커널이 앞 block으로 읽는 자리.
#[repr(align(16))]
struct Zeros(#[allow(dead_code)] [u8; 192]);
static ZEROS: Zeros = Zeros([0; 192]);

// 어셈블리가 읽는 자리. `Constants`의 순서를 바꾸면 여기서 컴파일이 멈춘다.
const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(Constants, exp) == 16 && offset_of!(Constants, low) == 36 && offset_of!(Constants, high) == 40);
    assert!(offset_of!(Constants, tanh_split) == 44 && offset_of!(Constants, tanh) == 48);
    assert!(offset_of!(Constants, gelu_t) == 68 && offset_of!(Constants, half) == 72);
    assert!(offset_of!(Constants, gelu_tanh_scale) == 76 && offset_of!(Constants, gelu) == 80);
    assert!(offset_of!(Constants, gelu_tanh_cube) == 112);
};

unsafe extern "C" {
    fn nn_quantize(blocks: usize, x: *const f32, scale: *mut u8, values: *mut u8, group_step: usize, block_step: usize);
    fn nn_mul1_neon(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32);
    fn nn_mul1_dotprod(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32);
    fn nn_mul4_i8mm(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32, step: usize);
    fn nn_mul1_q4_neon(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32);
    fn nn_mul1_q4_dotprod(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32);
    fn nn_mul4_q4_i8mm(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32, step: usize);
    fn nn_mul1_s4_neon(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32);
    fn nn_mul1_s4_dotprod(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32);
    fn nn_mul4_s4_i8mm(blocks: usize, panel: *const u8, x: *const u8, out: *mut f32, step: usize);
    fn nn_dot4(count: usize, rows: *const f32, step: usize, x: *const f32, out: *mut f32);
    fn nn_dot4_f16(count: usize, rows: *const u16, step: usize, x: *const f32, out: *mut f32);
    fn nn_axpy4(count: usize, rows: *const f32, step: usize, weights: *const f32, out: *mut f32);
    fn nn_axpy4_f16(count: usize, rows: *const u16, step: usize, weights: *const f32, out: *mut f32);
    fn nn_gemm(depth: usize, a: *const f32, b: *const f32, out: *mut f32, step: usize);
    fn nn_depthwise(length: usize, x: *const f32, x_step: usize, w: *const f32, w_step: usize, out: *mut f32);
    fn nn_exp(count: usize, x: *const f32, out: *mut f32);
    fn nn_sigmoid(count: usize, x: *const f32, out: *mut f32);
    fn nn_silu(count: usize, x: *const f32, out: *mut f32);
    fn nn_tanh(count: usize, x: *const f32, out: *mut f32);
    fn nn_gelu(count: usize, x: *const f32, out: *mut f32);
    fn nn_gelu_tanh(count: usize, x: *const f32, out: *mut f32);
    fn nn_exp_sum(count: usize, x: *mut f32, max: f32, scale: f32) -> f32;
    fn nn_f16_to_f32(count: usize, x: *const u16, out: *mut f32);
    fn nn_f32_to_f16(count: usize, x: *const f32, out: *mut u16);
}

global_asm!(
    r#"
    .arch_extension dotprod
    .arch_extension i8mm

    .macro nn_begin name
    .section .text.\name,"ax",%progbits
    .globl \name
    .hidden \name
    .type \name,%function
    .p2align 6
\name:
    .endm

    .macro nn_end name
    .size \name, . - \name
    .endm

// `.macro` 안의 `.irp`에서는 `\()`를 쓸 수 없어 레지스터 하나를 다루는 매크로를 따로 둔다.
    .macro nn_zero i
    movi v\i\().4s, #0
    .endm
    .macro nn_copy d, a
    mov v\d\().16b, v\a\().16b
    .endm
    .macro nn_spread i
    ld1r {{v\i\().4s}}, [x10], #4
    .endm

// ---- 양자화 ----
// 절댓값의 최댓값으로 배율을 정하고, 32개를 i8로 줄여 8바이트씩 나누어 적는다.
    nn_begin nn_quantize
    cbz x0, 2f
    movz w9, #0x42fe, lsl #16
    fmov s17, w9                    // 127
    movz w9, #0x4260
    movk w9, #0x0da2, lsl #16
    fmov s16, w9                    // TINY
    movi v31.4s, #0
1:  ldp q0, q1, [x1], #32
    ldp q2, q3, [x1], #32
    ldp q4, q5, [x1], #32
    ldp q6, q7, [x1], #32
    fabs v18.4s, v0.4s
    fabs v19.4s, v1.4s
    fabs v20.4s, v2.4s
    fabs v21.4s, v3.4s
    fabs v22.4s, v4.4s
    fabs v23.4s, v5.4s
    fabs v24.4s, v6.4s
    fabs v25.4s, v7.4s
    fmaxnm v18.4s, v18.4s, v19.4s
    fmaxnm v20.4s, v20.4s, v21.4s
    fmaxnm v22.4s, v22.4s, v23.4s
    fmaxnm v24.4s, v24.4s, v25.4s
    fmaxnm v18.4s, v18.4s, v20.4s
    fmaxnm v22.4s, v22.4s, v24.4s
    fmaxnm v18.4s, v18.4s, v22.4s
    fmaxnmv s26, v18.4s
    fdiv s27, s26, s17
    fdiv s28, s17, s26
    fcmp s26, s16
    fcsel s27, s31, s27, mi
    fcsel s28, s31, s28, mi
    str s27, [x2]
    add x2, x2, x5
    .irp i, 0, 1, 2, 3, 4, 5, 6, 7
    fmul v\i\().4s, v\i\().4s, v28.s[0]
    fcvtns v\i\().4s, v\i\().4s
    .endr
    uzp1 v0.8h, v0.8h, v1.8h
    uzp1 v2.8h, v2.8h, v3.8h
    uzp1 v4.8h, v4.8h, v5.8h
    uzp1 v6.8h, v6.8h, v7.8h
    uzp1 v0.16b, v0.16b, v2.16b
    uzp1 v4.16b, v4.16b, v6.16b
    mov x6, x3
    str d0, [x6]
    add x6, x6, x4
    st1 {{v0.d}}[1], [x6], x4
    str d4, [x6]
    add x6, x6, x4
    st1 {{v4.d}}[1], [x6]
    add x3, x3, x5
    subs x0, x0, #1
    b.ne 1b
2:  ret
    nn_end nn_quantize

// ---- 8비트 가중치 × 입력 행 하나 ----
// block 두 개의 정수 곱을 함께 하고, 그 사이에 앞서 구한 두 block의 합을 f32로 바꾸어 더한다. 정수 합 한 벌(레지스터 8개)을
// 두 개 두고 번갈아 쓴다. 한 block씩 계산하면 앞 결과를 기다리느라 파이프의 절반이 빈다.
// `sdot` 하나가 두 행의 8바이트씩을 곱한다. 합 4개는 [행 a의 앞, 행 a의 뒤, 행 b의 앞, 행 b의 뒤]다.
// x1, x2: 지금 가중치와 입력, x5, x6: 앞의 두 block, x7, x8: 두 block의 입력 값, v6, v7: 출력 8개의 합
    .macro nn_mul1_sdot a, b, c, d, e, f, g, h, offset
    ld1r {{v0.2d}}, [x7], #8
    ld1r {{v1.2d}}, [x8], #8
    ldp q2, q3, [x1, #(16 + \offset)]
    sdot v\a\().4s, v2.16b, v0.16b
    sdot v\b\().4s, v3.16b, v0.16b
    ldp q2, q3, [x1, #(48 + \offset)]
    sdot v\c\().4s, v2.16b, v0.16b
    sdot v\d\().4s, v3.16b, v0.16b
    ldp q2, q3, [x1, #(288 + \offset)]
    sdot v\e\().4s, v2.16b, v1.16b
    sdot v\f\().4s, v3.16b, v1.16b
    ldp q2, q3, [x1, #(320 + \offset)]
    sdot v\g\().4s, v2.16b, v1.16b
    sdot v\h\().4s, v3.16b, v1.16b
    .endm
    .macro nn_mul1_float1 a, b, c, d, e, f, g, h
    addp v\a\().4s, v\a\().4s, v\b\().4s
    addp v\c\().4s, v\c\().4s, v\d\().4s
    addp v\e\().4s, v\e\().4s, v\f\().4s
    addp v\g\().4s, v\g\().4s, v\h\().4s
    .endm
    .macro nn_mul1_float2 a, b, c, d, e, f, g, h
    ldr q4, [x5]
    ldr s\b, [x6]
    scvtf v\a\().4s, v\a\().4s
    scvtf v\c\().4s, v\c\().4s
    scvtf v\e\().4s, v\e\().4s
    scvtf v\g\().4s, v\g\().4s
    fcvtl2 v5.4s, v4.8h
    fcvtl v4.4s, v4.4h
    .endm
    .macro nn_mul1_float3 a, b, c, d, e, f, g, h
    ldr q\f, [x5, #272]
    ldr s\d, [x6, #36]
    fmul v4.4s, v4.4s, v\b\().s[0]
    fmul v5.4s, v5.4s, v\b\().s[0]
    fcvtl2 v\h\().4s, v\f\().8h
    fcvtl v\f\().4s, v\f\().4h
    fmla v6.4s, v\a\().4s, v4.4s
    fmla v7.4s, v\c\().4s, v5.4s
    .endm
    .macro nn_mul1_float4 a, b, c, d, e, f, g, h
    fmul v\f\().4s, v\f\().4s, v\d\().s[0]
    fmul v\h\().4s, v\h\().4s, v\d\().s[0]
    fmla v6.4s, v\e\().4s, v\f\().4s
    fmla v7.4s, v\g\().4s, v\h\().4s
    .endm
    .macro nn_mul1_pair a, b, c, d, e, f, g, h, p, q, r, s, t, u, v, w
    movi v2.4s, #0
    add x7, x2, #4
    add x8, x2, #40
    .irp i, \a, \b, \c, \d, \e, \f, \g, \h
    nn_copy \i, 2
    .endr
    nn_mul1_sdot \a, \b, \c, \d, \e, \f, \g, \h, 0
    nn_mul1_float1 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1_sdot \a, \b, \c, \d, \e, \f, \g, \h, 64
    nn_mul1_float2 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1_sdot \a, \b, \c, \d, \e, \f, \g, \h, 128
    nn_mul1_float3 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1_sdot \a, \b, \c, \d, \e, \f, \g, \h, 192
    nn_mul1_float4 \p, \q, \r, \s, \t, \u, \v, \w
    mov x5, x1
    mov x6, x2
    add x1, x1, #544
    add x2, x2, #72
    .endm
    .macro nn_mul1_flush p, q, r, s, t, u, v, w
    nn_mul1_float1 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1_float2 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1_float3 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1_float4 \p, \q, \r, \s, \t, \u, \v, \w
    .endm
    nn_begin nn_mul1_dotprod
    movi v6.4s, #0
    movi v7.4s, #0
    lsr x9, x0, #1
    cbz x9, 3f
    // 첫 번째에는 앞의 합이 없으므로 0을 더한다.
    .irp i, 24, 25, 26, 27, 28, 29, 30, 31
    nn_zero \i
    .endr
    mov x5, x1
    mov x6, x2
1:  nn_mul1_pair 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    subs x9, x9, #1
    b.eq 2f
    nn_mul1_pair 24, 25, 26, 27, 28, 29, 30, 31, 16, 17, 18, 19, 20, 21, 22, 23
    subs x9, x9, #1
    b.ne 1b
    nn_mul1_flush 24, 25, 26, 27, 28, 29, 30, 31
    b 3f
2:  nn_mul1_flush 16, 17, 18, 19, 20, 21, 22, 23
3:  tbz x0, #0, 4f
    // block의 수가 홀수면 하나가 남는다.
    ldr s0, [x2], #4
    ldr q5, [x1], #16
    .irp i, 16, 17, 18, 19
    nn_zero \i
    .endr
    .rept 4
    ld1r {{v1.2d}}, [x2], #8
    ldp q2, q3, [x1], #32
    sdot v16.4s, v2.16b, v1.16b
    sdot v17.4s, v3.16b, v1.16b
    ldp q2, q3, [x1], #32
    sdot v18.4s, v2.16b, v1.16b
    sdot v19.4s, v3.16b, v1.16b
    .endr
    addp v16.4s, v16.4s, v17.4s
    addp v18.4s, v18.4s, v19.4s
    fcvtl v4.4s, v5.4h
    fcvtl2 v5.4s, v5.8h
    scvtf v16.4s, v16.4s
    scvtf v18.4s, v18.4s
    fmul v4.4s, v4.4s, v0.s[0]
    fmul v5.4s, v5.4s, v0.s[0]
    fmla v6.4s, v16.4s, v4.4s
    fmla v7.4s, v18.4s, v5.4s
4:  stp q6, q7, [x3]
    ret
    nn_end nn_mul1_dotprod

// `sdot`이 없는 CPU. 곱 두 개를 i16에 더해도 127 × 128 × 2라서 넘치지 않는다.
    .macro nn_neon_rows a, b, w0, w1, x0, x1
    smull v28.8h, v\w0\().8b, v\x0\().8b
    smull2 v29.8h, v\w0\().16b, v\x0\().16b
    smlal v28.8h, v\w1\().8b, v\x1\().8b
    smlal2 v29.8h, v\w1\().16b, v\x1\().16b
    sadalp v\a\().4s, v28.8h
    sadalp v\b\().4s, v29.8h
    .endm
    .macro nn_neon_groups x0, x1
    ldp q4, q5, [x1], #32
    ldp q6, q7, [x1], #32
    ldp q24, q25, [x1], #32
    ldp q26, q27, [x1], #32
    nn_neon_rows 16, 17, 4, 24, \x0, \x1
    nn_neon_rows 18, 19, 5, 25, \x0, \x1
    nn_neon_rows 20, 21, 6, 26, \x0, \x1
    nn_neon_rows 22, 23, 7, 27, \x0, \x1
    .endm
    nn_begin nn_mul1_neon
    stp d8, d9, [sp, #-16]!
    movi v8.4s, #0
    movi v9.4s, #0
    cbz x0, 2f
1:  ldr s30, [x2], #4
    ldp q1, q3, [x2], #32
    ldr q31, [x1], #16
    .irp i, 16, 17, 18, 19, 20, 21, 22, 23
    nn_zero \i
    .endr
    dup v0.2d, v1.d[0]
    dup v1.2d, v1.d[1]
    dup v2.2d, v3.d[0]
    dup v3.2d, v3.d[1]
    nn_neon_groups 0, 1
    nn_neon_groups 2, 3
    addp v16.4s, v16.4s, v17.4s
    addp v18.4s, v18.4s, v19.4s
    addp v20.4s, v20.4s, v21.4s
    addp v22.4s, v22.4s, v23.4s
    addp v16.4s, v16.4s, v18.4s
    addp v20.4s, v20.4s, v22.4s
    fcvtl v4.4s, v31.4h
    fcvtl2 v5.4s, v31.8h
    scvtf v16.4s, v16.4s
    scvtf v20.4s, v20.4s
    fmul v4.4s, v4.4s, v30.s[0]
    fmul v5.4s, v5.4s, v30.s[0]
    fmla v8.4s, v16.4s, v4.4s
    fmla v9.4s, v20.4s, v5.4s
    subs x0, x0, #1
    b.ne 1b
2:  stp q8, q9, [x3]
    ldp d8, d9, [sp], #16
    ret
    nn_end nn_mul1_neon

// ---- 8비트 가중치 × 입력 행 4개 ----
// `smmla` 하나가 입력 두 행과 가중치 두 행의 곱 4개를 낸다: [x0·w0, x0·w1, x1·w0, x1·w1]. f32로 더하는 동안에도 이
// 2 × 2 배치를 유지하고 끝에서 한 번만 행으로 모은다.
// 정수 합은 v16~v23과 v8~v15를 block마다 번갈아 쓰고, 앞 block의 합은 다음 block의 정수 곱 사이에서 f32로 바꾸어 v24~v31에
// 더한다. 각 벌의 앞 4개가 입력 행 0과 1, 뒤 4개가 2와 3이다.
// x1, x2: 지금 가중치와 입력, x5, x6: 앞 block, v4, v5: 앞 block의 입력 배율
    .macro nn_mul4_int a, b, c, d, offset
    ldp q2, q3, [x1, #\offset]
    smmla v\a\().4s, v0.16b, v2.16b
    smmla v\b\().4s, v0.16b, v3.16b
    smmla v\c\().4s, v1.16b, v2.16b
    smmla v\d\().4s, v1.16b, v3.16b
    .endm
// 가중치 두 행의 배율로 앞 block의 합 p(입력 행 0, 1)와 q(2, 3)를 f32로 더한다.
    .macro nn_mul4_scale p, q
    ld1r {{v6.4s}}, [x5], #4
    scvtf v\p\().4s, v\p\().4s
    fcvtl v6.4s, v6.4h
    scvtf v\q\().4s, v\q\().4s
    .endm
    .macro nn_mul4_add p, q, to_p, to_q
    fmul v7.4s, v6.4s, v5.4s
    fmul v6.4s, v6.4s, v4.4s
    fmla v\to_q\().4s, v\q\().4s, v7.4s
    fmla v\to_p\().4s, v\p\().4s, v6.4s
    .endm
    .macro nn_mul4_prepare
    ldr q4, [x6]
    zip2 v5.4s, v4.4s, v4.4s
    zip1 v4.4s, v4.4s, v4.4s
    .endm
    .macro nn_mul4_block a, b, c, d, e, f, g, h, p, q, r, s, t, u, v, w
    movi v3.4s, #0
    nn_mul4_prepare
    .irp i, \a, \b, \c, \d, \e, \f, \g, \h
    nn_copy \i, 3
    .endr
    ldp q0, q1, [x2, #16]
    nn_mul4_int \a, \b, \e, \f, 16
    nn_mul4_scale \p, \t
    nn_mul4_int \c, \d, \g, \h, 48
    nn_mul4_add \p, \t, 24, 28
    ldp q0, q1, [x2, #48]
    nn_mul4_int \a, \b, \e, \f, 80
    nn_mul4_scale \q, \u
    nn_mul4_int \c, \d, \g, \h, 112
    nn_mul4_add \q, \u, 25, 29
    ldp q0, q1, [x2, #80]
    nn_mul4_int \a, \b, \e, \f, 144
    nn_mul4_scale \r, \v
    nn_mul4_int \c, \d, \g, \h, 176
    nn_mul4_add \r, \v, 26, 30
    ldp q0, q1, [x2, #112]
    nn_mul4_int \a, \b, \e, \f, 208
    nn_mul4_scale \s, \w
    nn_mul4_int \c, \d, \g, \h, 240
    nn_mul4_add \s, \w, 27, 31
    mov x5, x1
    mov x6, x2
    add x1, x1, #272
    add x2, x2, #144
    .endm
    .macro nn_mul4_flush p, q, r, s, t, u, v, w
    nn_mul4_prepare
    nn_mul4_scale \p, \t
    nn_mul4_add \p, \t, 24, 28
    nn_mul4_scale \q, \u
    nn_mul4_add \q, \u, 25, 29
    nn_mul4_scale \r, \v
    nn_mul4_add \r, \v, 26, 30
    nn_mul4_scale \s, \w
    nn_mul4_add \s, \w, 27, 31
    .endm
// 레지스터를 저장하고 f32 합을 0으로 둔다.
    .macro nn_mul4_enter
    stp d8, d9, [sp, #-64]!
    stp d10, d11, [sp, #16]
    stp d12, d13, [sp, #32]
    stp d14, d15, [sp, #48]
    .irp i, 24, 25, 26, 27, 28, 29, 30, 31
    nn_zero \i
    .endr
    .endm
// f32 합을 행으로 모아 적고 레지스터를 되돌린다.
    .macro nn_mul4_leave
    zip1 v0.2d, v24.2d, v25.2d
    zip1 v1.2d, v26.2d, v27.2d
    zip2 v2.2d, v24.2d, v25.2d
    zip2 v3.2d, v26.2d, v27.2d
    zip1 v4.2d, v28.2d, v29.2d
    zip1 v5.2d, v30.2d, v31.2d
    zip2 v6.2d, v28.2d, v29.2d
    zip2 v7.2d, v30.2d, v31.2d
    stp q0, q1, [x3]
    add x3, x3, x4
    stp q2, q3, [x3]
    add x3, x3, x4
    stp q4, q5, [x3]
    add x3, x3, x4
    stp q6, q7, [x3]
    ldp d10, d11, [sp, #16]
    ldp d12, d13, [sp, #32]
    ldp d14, d15, [sp, #48]
    ldp d8, d9, [sp], #64
    .endm
    nn_begin nn_mul4_i8mm
    nn_mul4_enter
    cbz x0, 3f
    // 첫 block에는 앞의 합이 없으므로 0을 더한다.
    .irp i, 8, 9, 10, 11, 12, 13, 14, 15
    nn_zero \i
    .endr
    mov x5, x1
    mov x6, x2
1:  nn_mul4_block 16, 17, 18, 19, 20, 21, 22, 23, 8, 9, 10, 11, 12, 13, 14, 15
    subs x0, x0, #1
    b.eq 2f
    nn_mul4_block 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23
    subs x0, x0, #1
    b.ne 1b
    nn_mul4_flush 8, 9, 10, 11, 12, 13, 14, 15
    b 3f
2:  nn_mul4_flush 16, 17, 18, 19, 20, 21, 22, 23
3:  nn_mul4_leave
    ret
    nn_end nn_mul4_i8mm

// ---- 4비트 가중치 ----
// 계산의 순서와 레지스터의 쓰임은 8비트와 같다. 다른 점은 둘이다. 바이트 하나에 든 두 값을 나누고, block마다 최솟값과 입력의
// 합을 곱해 더한다. 값은 0~15라서 부호 있는 i8로 곱해도 된다.
// 읽기는 벡터 파이프를 쓰지 않으므로 아래와 위 4비트를 나눌 때 같은 자리를 두 번 읽는다.
    .macro nn_nibble i, high, mask
    .if \high
    ushr v\i\().16b, v\i\().16b, #4
    .else
    and v\i\().16b, v\i\().16b, v\mask\().16b
    .endif
    .endm

// x7, x8: 두 block의 입력 값, v8: 0x0f
    .macro nn_mul1q_sdot a, b, c, d, e, f, g, h, offset, high, data, step
    ld1r {{v0.2d}}, [x7], #8
    ld1r {{v1.2d}}, [x8], #8
    ldp q2, q3, [x1, #(\data + \offset)]
    nn_nibble 2, \high, 8
    nn_nibble 3, \high, 8
    sdot v\a\().4s, v2.16b, v0.16b
    sdot v\b\().4s, v3.16b, v0.16b
    ldp q2, q3, [x1, #(\data + 32 + \offset)]
    nn_nibble 2, \high, 8
    nn_nibble 3, \high, 8
    sdot v\c\().4s, v2.16b, v0.16b
    sdot v\d\().4s, v3.16b, v0.16b
    ldp q2, q3, [x1, #(\step + \data + \offset)]
    nn_nibble 2, \high, 8
    nn_nibble 3, \high, 8
    sdot v\e\().4s, v2.16b, v1.16b
    sdot v\f\().4s, v3.16b, v1.16b
    ldp q2, q3, [x1, #(\step + \data + 32 + \offset)]
    nn_nibble 2, \high, 8
    nn_nibble 3, \high, 8
    sdot v\g\().4s, v2.16b, v1.16b
    sdot v\h\().4s, v3.16b, v1.16b
    .endm
// v\b와 v\d의 앞 두 lane은 block의 [입력 배율, 배율을 곱한 입력의 합]이다.
    .macro nn_mul1q_float2 a, b, c, d, e, f, g, h
    ldr q4, [x5]
    ldr d\b, [x6]
    scvtf v\a\().4s, v\a\().4s
    scvtf v\c\().4s, v\c\().4s
    scvtf v\e\().4s, v\e\().4s
    scvtf v\g\().4s, v\g\().4s
    fcvtl2 v5.4s, v4.8h
    fcvtl v4.4s, v4.4h
    .endm
    .macro nn_mul1q_float3 a, b, c, d, e, f, g, h, step, least
    fmul v4.4s, v4.4s, v\b\().s[0]
    fmul v5.4s, v5.4s, v\b\().s[0]
    ldr q\f, [x5, #\step]
    ldr d\d, [x6, #40]
    fmla v6.4s, v\a\().4s, v4.4s
    fmla v7.4s, v\c\().4s, v5.4s
    ldr q4, [x5, #\least]
    fcvtl2 v\h\().4s, v\f\().8h
    fcvtl v\f\().4s, v\f\().4h
    fcvtl2 v5.4s, v4.8h
    fcvtl v4.4s, v4.4h
    fmla v6.4s, v4.4s, v\b\().s[1]
    fmla v7.4s, v5.4s, v\b\().s[1]
    .endm
    .macro nn_mul1q_float4 a, b, c, d, e, f, g, h, step, least
    fmul v\f\().4s, v\f\().4s, v\d\().s[0]
    fmul v\h\().4s, v\h\().4s, v\d\().s[0]
    ldr q4, [x5, #(\step + \least)]
    fmla v6.4s, v\e\().4s, v\f\().4s
    fmla v7.4s, v\g\().4s, v\h\().4s
    fcvtl2 v5.4s, v4.8h
    fcvtl v4.4s, v4.4h
    fmla v6.4s, v4.4s, v\d\().s[1]
    fmla v7.4s, v5.4s, v\d\().s[1]
    .endm
    .macro nn_mul1q_pair a, b, c, d, e, f, g, h, p, q, r, s, t, u, v, w, data, step, least
    movi v2.4s, #0
    add x7, x2, #8
    add x8, x2, #48
    .irp i, \a, \b, \c, \d, \e, \f, \g, \h
    nn_copy \i, 2
    .endr
    nn_mul1q_sdot \a, \b, \c, \d, \e, \f, \g, \h, 0, 0, \data, \step
    nn_mul1_float1 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1q_sdot \a, \b, \c, \d, \e, \f, \g, \h, 64, 0, \data, \step
    nn_mul1q_float2 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1q_sdot \a, \b, \c, \d, \e, \f, \g, \h, 0, 1, \data, \step
    nn_mul1q_float3 \p, \q, \r, \s, \t, \u, \v, \w, \step, \least
    nn_mul1q_sdot \a, \b, \c, \d, \e, \f, \g, \h, 64, 1, \data, \step
    nn_mul1q_float4 \p, \q, \r, \s, \t, \u, \v, \w, \step, \least
    mov x5, x1
    mov x6, x2
    add x1, x1, #(2 * \step)
    add x2, x2, #80
    .endm
    .macro nn_mul1q_flush p, q, r, s, t, u, v, w, step, least
    nn_mul1_float1 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1q_float2 \p, \q, \r, \s, \t, \u, \v, \w
    nn_mul1q_float3 \p, \q, \r, \s, \t, \u, \v, \w, \step, \least
    nn_mul1q_float4 \p, \q, \r, \s, \t, \u, \v, \w, \step, \least
    .endm
    .macro nn_mul1q_single offset, high, data
    ld1r {{v1.2d}}, [x7], #8
    ldp q2, q3, [x1, #(\data + \offset)]
    nn_nibble 2, \high, 8
    nn_nibble 3, \high, 8
    sdot v16.4s, v2.16b, v1.16b
    sdot v17.4s, v3.16b, v1.16b
    ldp q2, q3, [x1, #(\data + 32 + \offset)]
    nn_nibble 2, \high, 8
    nn_nibble 3, \high, 8
    sdot v18.4s, v2.16b, v1.16b
    sdot v19.4s, v3.16b, v1.16b
    .endm
    .macro nn_mul1q_kernel name, data, step, least
    nn_begin \name
    str d8, [sp, #-16]!
    movi v8.16b, #15
    movi v6.4s, #0
    movi v7.4s, #0
    lsr x9, x0, #1
    cbz x9, 3f
    // 첫 번째에는 앞의 합이 없다. 정수 합은 0이지만 최솟값은 0이 아니므로 0으로 채운 자리를 앞 block으로 쓴다.
    .irp i, 24, 25, 26, 27, 28, 29, 30, 31
    nn_zero \i
    .endr
    adrp x5, {zeros}
    add x5, x5, :lo12:{zeros}
    mov x6, x5
1:  nn_mul1q_pair 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, \data, \step, \least
    subs x9, x9, #1
    b.eq 2f
    nn_mul1q_pair 24, 25, 26, 27, 28, 29, 30, 31, 16, 17, 18, 19, 20, 21, 22, 23, \data, \step, \least
    subs x9, x9, #1
    b.ne 1b
    nn_mul1q_flush 24, 25, 26, 27, 28, 29, 30, 31, \step, \least
    b 3f
2:  nn_mul1q_flush 16, 17, 18, 19, 20, 21, 22, 23, \step, \least
3:  tbz x0, #0, 4f
    add x7, x2, #8
    .irp i, 16, 17, 18, 19
    nn_zero \i
    .endr
    nn_mul1q_single 0, 0, \data
    nn_mul1q_single 64, 0, \data
    nn_mul1q_single 0, 1, \data
    nn_mul1q_single 64, 1, \data
    ldr d0, [x2]
    ldr q5, [x1]
    ldr q21, [x1, #\least]
    addp v16.4s, v16.4s, v17.4s
    addp v18.4s, v18.4s, v19.4s
    fcvtl v4.4s, v5.4h
    fcvtl2 v5.4s, v5.8h
    fcvtl v20.4s, v21.4h
    fcvtl2 v21.4s, v21.8h
    scvtf v16.4s, v16.4s
    scvtf v18.4s, v18.4s
    fmul v4.4s, v4.4s, v0.s[0]
    fmul v5.4s, v5.4s, v0.s[0]
    fmla v6.4s, v16.4s, v4.4s
    fmla v7.4s, v18.4s, v5.4s
    fmla v6.4s, v20.4s, v0.s[1]
    fmla v7.4s, v21.4s, v0.s[1]
4:  stp q6, q7, [x3]
    ldr d8, [sp], #16
    ret
    nn_end \name
    .endm
    nn_mul1q_kernel nn_mul1_q4_dotprod, 32, 160, 16
    nn_mul1q_kernel nn_mul1_s4_dotprod, 16, 144, 0

    .macro nn_neon_groups_q4 x0, x1, high, data
    ldp q4, q5, [x1, #\data]
    ldp q6, q7, [x1, #(\data + 32)]
    ldp q24, q25, [x1, #(\data + 64)]
    ldp q26, q27, [x1, #(\data + 96)]
    .irp i, 4, 5, 6, 7, 24, 25, 26, 27
    nn_nibble \i, \high, 10
    .endr
    nn_neon_rows 16, 17, 4, 24, \x0, \x1
    nn_neon_rows 18, 19, 5, 25, \x0, \x1
    nn_neon_rows 20, 21, 6, 26, \x0, \x1
    nn_neon_rows 22, 23, 7, 27, \x0, \x1
    .endm
    .macro nn_neon_q4_kernel name, data, step, least
    nn_begin \name
    stp d8, d9, [sp, #-32]!
    str d10, [sp, #16]
    movi v10.16b, #15
    movi v8.4s, #0
    movi v9.4s, #0
    cbz x0, 2f
1:  ldr d30, [x2], #8
    ldp q1, q3, [x2], #32
    .irp i, 16, 17, 18, 19, 20, 21, 22, 23
    nn_zero \i
    .endr
    dup v0.2d, v1.d[0]
    dup v1.2d, v1.d[1]
    dup v2.2d, v3.d[0]
    dup v3.2d, v3.d[1]
    nn_neon_groups_q4 0, 1, 0, \data
    nn_neon_groups_q4 2, 3, 1, \data
    ldr q29, [x1, #\least]
    ldr q31, [x1], #\step
    addp v16.4s, v16.4s, v17.4s
    addp v18.4s, v18.4s, v19.4s
    addp v20.4s, v20.4s, v21.4s
    addp v22.4s, v22.4s, v23.4s
    addp v16.4s, v16.4s, v18.4s
    addp v20.4s, v20.4s, v22.4s
    fcvtl v4.4s, v31.4h
    fcvtl2 v5.4s, v31.8h
    fcvtl v6.4s, v29.4h
    fcvtl2 v7.4s, v29.8h
    scvtf v16.4s, v16.4s
    scvtf v20.4s, v20.4s
    fmul v4.4s, v4.4s, v30.s[0]
    fmul v5.4s, v5.4s, v30.s[0]
    fmla v8.4s, v16.4s, v4.4s
    fmla v9.4s, v20.4s, v5.4s
    fmla v8.4s, v6.4s, v30.s[1]
    fmla v9.4s, v7.4s, v30.s[1]
    subs x0, x0, #1
    b.ne 1b
2:  stp q8, q9, [x3]
    ldr d10, [sp, #16]
    ldp d8, d9, [sp], #32
    ret
    nn_end \name
    .endm
    nn_neon_q4_kernel nn_mul1_q4_neon, 32, 160, 16
    nn_neon_q4_kernel nn_mul1_s4_neon, 16, 144, 0

// x7: 앞 block의 최솟값. 최솟값이 없는 배치에서는 배율을 다시 읽는다
    .macro nn_mul4q_int a, b, c, d, offset, high, data
    ldp q2, q3, [x1, #(\data + \offset)]
    .if \high == 0
    movi v6.16b, #15
    .endif
    nn_nibble 2, \high, 6
    nn_nibble 3, \high, 6
    smmla v\a\().4s, v0.16b, v2.16b
    smmla v\b\().4s, v0.16b, v3.16b
    smmla v\c\().4s, v1.16b, v2.16b
    smmla v\d\().4s, v1.16b, v3.16b
    .endm
    .macro nn_mul4q_scale p, q
    scvtf v\p\().4s, v\p\().4s
    scvtf v\q\().4s, v\q\().4s
    .endm
    .macro nn_mul4q_add p, q, to_p, to_q
    ld1r {{v6.4s}}, [x5], #4
    ldr q3, [x6, #16]
    fcvtl v6.4s, v6.4h
    zip1 v2.4s, v3.4s, v3.4s
    fmul v7.4s, v6.4s, v5.4s
    fmul v6.4s, v6.4s, v4.4s
    zip2 v3.4s, v3.4s, v3.4s
    fmla v\to_q\().4s, v\q\().4s, v7.4s
    fmla v\to_p\().4s, v\p\().4s, v6.4s
    ld1r {{v6.4s}}, [x7], #4
    fcvtl v6.4s, v6.4h
    fmla v\to_p\().4s, v6.4s, v2.4s
    fmla v\to_q\().4s, v6.4s, v3.4s
    .endm
    .macro nn_mul4q_block a, b, c, d, e, f, g, h, p, q, r, s, t, u, v, w, data, step, least
    movi v3.4s, #0
    nn_mul4_prepare
    .irp i, \a, \b, \c, \d, \e, \f, \g, \h
    nn_copy \i, 3
    .endr
    ldp q0, q1, [x2, #32]
    nn_mul4q_int \a, \b, \e, \f, 0, 0, \data
    nn_mul4q_scale \p, \t
    nn_mul4q_int \c, \d, \g, \h, 32, 0, \data
    nn_mul4q_add \p, \t, 24, 28
    ldp q0, q1, [x2, #64]
    nn_mul4q_int \a, \b, \e, \f, 64, 0, \data
    nn_mul4q_scale \q, \u
    nn_mul4q_int \c, \d, \g, \h, 96, 0, \data
    nn_mul4q_add \q, \u, 25, 29
    ldp q0, q1, [x2, #96]
    nn_mul4q_int \a, \b, \e, \f, 0, 1, \data
    nn_mul4q_scale \r, \v
    nn_mul4q_int \c, \d, \g, \h, 32, 1, \data
    nn_mul4q_add \r, \v, 26, 30
    ldp q0, q1, [x2, #128]
    nn_mul4q_int \a, \b, \e, \f, 64, 1, \data
    nn_mul4q_scale \s, \w
    nn_mul4q_int \c, \d, \g, \h, 96, 1, \data
    nn_mul4q_add \s, \w, 27, 31
    mov x5, x1
    mov x6, x2
    add x7, x1, #\least
    add x1, x1, #\step
    add x2, x2, #160
    .endm
    .macro nn_mul4q_flush p, q, r, s, t, u, v, w
    nn_mul4_prepare
    nn_mul4q_scale \p, \t
    nn_mul4q_add \p, \t, 24, 28
    nn_mul4q_scale \q, \u
    nn_mul4q_add \q, \u, 25, 29
    nn_mul4q_scale \r, \v
    nn_mul4q_add \r, \v, 26, 30
    nn_mul4q_scale \s, \w
    nn_mul4q_add \s, \w, 27, 31
    .endm
    .macro nn_mul4q_kernel name, data, step, least
    nn_begin \name
    nn_mul4_enter
    cbz x0, 3f
    .irp i, 8, 9, 10, 11, 12, 13, 14, 15
    nn_zero \i
    .endr
    adrp x5, {zeros}
    add x5, x5, :lo12:{zeros}
    mov x6, x5
    add x7, x5, #16
1:  nn_mul4q_block 16, 17, 18, 19, 20, 21, 22, 23, 8, 9, 10, 11, 12, 13, 14, 15, \data, \step, \least
    subs x0, x0, #1
    b.eq 2f
    nn_mul4q_block 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, \data, \step, \least
    subs x0, x0, #1
    b.ne 1b
    nn_mul4q_flush 8, 9, 10, 11, 12, 13, 14, 15
    b 3f
2:  nn_mul4q_flush 16, 17, 18, 19, 20, 21, 22, 23
3:  nn_mul4_leave
    ret
    nn_end \name
    .endm
    nn_mul4q_kernel nn_mul4_q4_i8mm, 32, 160, 16
    nn_mul4q_kernel nn_mul4_s4_i8mm, 16, 144, 0

// ---- attention ----
    .macro nn_dot4_body name, half
    nn_begin \name
    add x5, x1, x2
    add x6, x5, x2
    add x7, x6, x2
    .irp i, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    nn_zero \i
    .endr
    cbz x0, 2f
1:  ldp q0, q1, [x3], #32
    ldp q2, q3, [x3], #32
    nn_dot4_row x1, 16, 17, 18, 19, \half
    nn_dot4_row x5, 20, 21, 22, 23, \half
    nn_dot4_row x6, 24, 25, 26, 27, \half
    nn_dot4_row x7, 28, 29, 30, 31, \half
    subs x0, x0, #1
    b.ne 1b
2:  nn_fold 16, 17, 18, 19
    nn_fold 20, 21, 22, 23
    nn_fold 24, 25, 26, 27
    nn_fold 28, 29, 30, 31
    faddp v16.4s, v16.4s, v20.4s
    faddp v24.4s, v24.4s, v28.4s
    faddp v16.4s, v16.4s, v24.4s
    str q16, [x4]
    ret
    nn_end \name
    .endm
    .macro nn_fold a, b, c, d
    fadd v\a\().4s, v\a\().4s, v\b\().4s
    fadd v\c\().4s, v\c\().4s, v\d\().4s
    fadd v\a\().4s, v\a\().4s, v\c\().4s
    .endm
    .macro nn_dot4_row row, a, b, c, d, half
    .if \half
    ldp q4, q6, [\row], #32
    fcvtl2 v5.4s, v4.8h
    fcvtl v4.4s, v4.4h
    fcvtl2 v7.4s, v6.8h
    fcvtl v6.4s, v6.4h
    .else
    ldp q4, q5, [\row], #32
    ldp q6, q7, [\row], #32
    .endif
    fmla v\a\().4s, v4.4s, v0.4s
    fmla v\b\().4s, v5.4s, v1.4s
    fmla v\c\().4s, v6.4s, v2.4s
    fmla v\d\().4s, v7.4s, v3.4s
    .endm
    nn_dot4_body nn_dot4, 0
    nn_dot4_body nn_dot4_f16, 1

    .macro nn_axpy4_row row, lane, half
    .if \half
    ldr q3, [\row], #16
    fcvtl2 v4.4s, v3.8h
    fcvtl v3.4s, v3.4h
    .else
    ldp q3, q4, [\row], #32
    .endif
    fmla v1.4s, v3.4s, v0.s[\lane]
    fmla v2.4s, v4.4s, v0.s[\lane]
    .endm
    .macro nn_axpy4_body name, half
    nn_begin \name
    cbz x0, 2f
    ldr q0, [x3]
    add x5, x1, x2
    add x6, x5, x2
    add x7, x6, x2
1:  ldp q1, q2, [x4]
    nn_axpy4_row x1, 0, \half
    nn_axpy4_row x5, 1, \half
    nn_axpy4_row x6, 2, \half
    nn_axpy4_row x7, 3, \half
    stp q1, q2, [x4], #32
    subs x0, x0, #1
    b.ne 1b
2:  ret
    nn_end \name
    .endm
    nn_axpy4_body nn_axpy4, 0
    nn_axpy4_body nn_axpy4_f16, 1

// ---- f32 행렬곱 8 × 12 ----
// 합 24개(v8~v31), B 3개(v0~v2), A 2개(v3, v4)로 레지스터 29개를 쓴다. 지연 4 cycle × 파이프 4개보다 합이 많아 기다리지 않는다.
    .macro nn_gemm_row a, b, c, from, lane
    fmla v\a\().4s, v0.4s, v\from\().s[\lane]
    fmla v\b\().4s, v1.4s, v\from\().s[\lane]
    fmla v\c\().4s, v2.4s, v\from\().s[\lane]
    .endm
    .macro nn_gemm_store a, b, c
    ldp q0, q1, [x3]
    ldr q2, [x3, #32]
    fadd v0.4s, v0.4s, v\a\().4s
    fadd v1.4s, v1.4s, v\b\().4s
    fadd v2.4s, v2.4s, v\c\().4s
    stp q0, q1, [x3]
    str q2, [x3, #32]
    add x3, x3, x4
    .endm
    nn_begin nn_gemm
    stp d8, d9, [sp, #-64]!
    stp d10, d11, [sp, #16]
    stp d12, d13, [sp, #32]
    stp d14, d15, [sp, #48]
    .irp i, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    nn_zero \i
    .endr
    cbz x0, 2f
1:  ldp q0, q1, [x2], #32
    ldr q2, [x2], #16
    ldp q3, q4, [x1], #32
    nn_gemm_row 8, 9, 10, 3, 0
    nn_gemm_row 11, 12, 13, 3, 1
    nn_gemm_row 14, 15, 16, 3, 2
    nn_gemm_row 17, 18, 19, 3, 3
    nn_gemm_row 20, 21, 22, 4, 0
    nn_gemm_row 23, 24, 25, 4, 1
    nn_gemm_row 26, 27, 28, 4, 2
    nn_gemm_row 29, 30, 31, 4, 3
    subs x0, x0, #1
    b.ne 1b
2:  nn_gemm_store 8, 9, 10
    nn_gemm_store 11, 12, 13
    nn_gemm_store 14, 15, 16
    nn_gemm_store 17, 18, 19
    nn_gemm_store 20, 21, 22
    nn_gemm_store 23, 24, 25
    nn_gemm_store 26, 27, 28
    nn_gemm_store 29, 30, 31
    ldp d10, d11, [sp, #16]
    ldp d12, d13, [sp, #32]
    ldp d14, d15, [sp, #48]
    ldp d8, d9, [sp], #64
    ret
    nn_end nn_gemm

// ---- depthwise 합성곱: 채널 32개, 시점 하나 ----
    nn_begin nn_depthwise
    .irp i, 16, 17, 18, 19, 20, 21, 22, 23
    nn_zero \i
    .endr
    cbz x0, 2f
1:  ldp q0, q1, [x1]
    ldp q2, q3, [x1, #32]
    ldp q4, q5, [x1, #64]
    ldp q6, q7, [x1, #96]
    ldp q24, q25, [x3]
    ldp q26, q27, [x3, #32]
    ldp q28, q29, [x3, #64]
    ldp q30, q31, [x3, #96]
    fmla v16.4s, v0.4s, v24.4s
    fmla v17.4s, v1.4s, v25.4s
    fmla v18.4s, v2.4s, v26.4s
    fmla v19.4s, v3.4s, v27.4s
    fmla v20.4s, v4.4s, v28.4s
    fmla v21.4s, v5.4s, v29.4s
    fmla v22.4s, v6.4s, v30.4s
    fmla v23.4s, v7.4s, v31.4s
    add x1, x1, x2
    add x3, x3, x4
    subs x0, x0, #1
    b.ne 1b
2:  stp q16, q17, [x5]
    stp q18, q19, [x5, #32]
    stp q20, q21, [x5, #64]
    stp q22, q23, [x5, #96]
    ret
    nn_end nn_depthwise

// ---- 지수 함수와 그것으로 만든 함수 ----
// 계산의 순서는 `scalar.rs`의 같은 이름의 함수와 같다. 한 번에 벡터 4개를 번갈아 계산한다. 벡터 하나를 계산하는 사슬이 길어
// (약 50 cycle) 하나씩 계산하면 파이프의 절반이 빈다.
// v0~v3은 값이고 v4~v7, v8~v11, v12~v15는 벡터마다 하나씩 쓰는 임시 값이다. 아래 매크로의 인자는 묶음의 첫 번호다.
// v16~v25는 상수다: v16 = [1/ln2, ln2의 위쪽, ln2의 아래쪽, 1], v17 = 1, v18~v22 = 다항식의 계수, v23 = 가장 작은 x,
// v24 = 가장 큰 x, v25 = 127. v26~v31은 함수마다 다르다. x9는 상수의 시작 주소다.
    .altmacro
    .macro nn_one2 op, d, a
    \op v\d\().4s, v\a\().4s
    .endm
    .macro nn_one3 op, d, a, b
    \op v\d\().4s, v\a\().4s, v\b\().4s
    .endm
    .macro nn_one_lane op, d, a, b, lane
    \op v\d\().4s, v\a\().4s, v\b\().s[\lane]
    .endm
    .macro nn_one_shift op, d, a, by
    \op v\d\().4s, v\a\().4s, #\by
    .endm
    .macro nn_one_bits op, d, a, b
    \op v\d\().16b, v\a\().16b, v\b\().16b
    .endm
// d = op(a)
    .macro nn_x op, d, a
    nn_one2 \op, \d, \a
    nn_one2 \op, %(\d+1), %(\a+1)
    nn_one2 \op, %(\d+2), %(\a+2)
    nn_one2 \op, %(\d+3), %(\a+3)
    .endm
// d = op(a, b)
    .macro nn_xx op, d, a, b
    nn_one3 \op, \d, \a, \b
    nn_one3 \op, %(\d+1), %(\a+1), %(\b+1)
    nn_one3 \op, %(\d+2), %(\a+2), %(\b+2)
    nn_one3 \op, %(\d+3), %(\a+3), %(\b+3)
    .endm
// d = op(a, 상수 c)
    .macro nn_xc op, d, a, c
    nn_one3 \op, \d, \a, \c
    nn_one3 \op, %(\d+1), %(\a+1), \c
    nn_one3 \op, %(\d+2), %(\a+2), \c
    nn_one3 \op, %(\d+3), %(\a+3), \c
    .endm
// d = op(상수 c, a)
    .macro nn_cx op, d, c, a
    nn_one3 \op, \d, \c, \a
    nn_one3 \op, %(\d+1), \c, %(\a+1)
    nn_one3 \op, %(\d+2), \c, %(\a+2)
    nn_one3 \op, %(\d+3), \c, %(\a+3)
    .endm
    .macro nn_xl op, d, a, c, lane
    nn_one_lane \op, \d, \a, \c, \lane
    nn_one_lane \op, %(\d+1), %(\a+1), \c, \lane
    nn_one_lane \op, %(\d+2), %(\a+2), \c, \lane
    nn_one_lane \op, %(\d+3), %(\a+3), \c, \lane
    .endm
    .macro nn_xs op, d, a, by
    nn_one_shift \op, \d, \a, \by
    nn_one_shift \op, %(\d+1), %(\a+1), \by
    nn_one_shift \op, %(\d+2), %(\a+2), \by
    nn_one_shift \op, %(\d+3), %(\a+3), \by
    .endm
// 상수 c를 네 레지스터에 복사한다.
    .macro nn_fill d, c
    nn_copy \d, \c
    nn_copy %(\d+1), \c
    nn_copy %(\d+2), \c
    nn_copy %(\d+3), \c
    .endm
// [x10]의 상수를 네 레지스터에 읽는다.
    .macro nn_next d
    nn_spread \d
    nn_copy %(\d+1), \d
    nn_copy %(\d+2), \d
    nn_copy %(\d+3), \d
    .endm

    .macro nn_exp_constants
    adrp x9, {constants}
    add x9, x9, :lo12:{constants}
    ldr q16, [x9]
    dup v17.4s, v16.s[3]
    add x10, x9, #16
    .irp i, 18, 19, 20, 21, 22, 23, 24
    nn_spread \i
    .endr
    movi v25.4s, #127
    .endm

// 값 = exp(값). 임시 값을 모두 쓴다.
    .macro nn_exp_body
    nn_xc fmax, 0, 0, 23
    nn_xc fmin, 0, 0, 24
    nn_xl fmul, 4, 0, 16, 0
    nn_x frintn, 4, 4
    nn_xl fmls, 0, 4, 16, 1
    nn_xl fmls, 0, 4, 16, 2
    nn_fill 12, 21
    nn_cx fmla, 12, 22, 0
    nn_fill 8, 20
    nn_xx fmla, 8, 12, 0
    nn_fill 12, 19
    nn_xx fmla, 12, 8, 0
    nn_fill 8, 18
    nn_xx fmla, 8, 12, 0
    nn_xx fmul, 12, 0, 0
    nn_x fcvtzs, 4, 4
    nn_xx fmla, 0, 8, 12
    nn_xs sshr, 12, 4, 1
    nn_xx sub, 4, 4, 12
    nn_xc fadd, 0, 0, 17
    nn_xc add, 12, 12, 25
    nn_xc add, 4, 4, 25
    nn_xs shl, 12, 12, 23
    nn_xs shl, 4, 4, 23
    nn_xx fmul, 0, 0, 12
    nn_xx fmul, 0, 0, 4
    .endm

    .macro nn_reload d
    nn_load_pair \d, %(\d+1), 0
    nn_load_pair %(\d+2), %(\d+3), 32
    .endm
    .macro nn_load_pair a, b, offset
    ldp q\a, q\b, [x1, #\offset]
    .endm

    .macro nn_sigmoid_body
    nn_x fneg, 0, 0
    nn_exp_body
    nn_xc fadd, 0, 0, 17
    nn_cx fdiv, 0, 17, 0
    .endm

    .macro nn_silu_body
    nn_sigmoid_body
    nn_reload 4
    nn_xx fmul, 0, 4, 0
    .endm

    .macro nn_gelu_tanh_constants
    add x10, x9, #112
    nn_spread 26
    add x10, x9, #76
    nn_spread 27
    .endm
    .macro nn_gelu_tanh_body
    nn_xx fmul, 4, 0, 0
    nn_xc fmul, 4, 4, 26
    nn_copy 8, 0
    nn_copy 9, 1
    nn_copy 10, 2
    nn_copy 11, 3
    nn_xx fmla, 0, 4, 8
    nn_xc fmul, 0, 0, 27
    nn_sigmoid_body
    nn_reload 4
    nn_xx fmul, 0, 4, 0
    .endm

    .macro nn_tanh_constants
    add x10, x9, #48
    .irp i, 26, 27, 28, 29, 30
    nn_spread \i
    .endr
    add x10, x9, #44
    nn_spread 31
    .endm
// |x|가 큰 쪽의 값은 스택에 두고, 작은 쪽은 부호가 있는 x로 계산한다. 홀함수라서 반올림까지 같다.
    .macro nn_tanh_body
    nn_x fabs, 0, 0
    nn_xx fadd, 0, 0, 0
    nn_exp_body
    nn_xc fadd, 0, 0, 17
    fmov v8.4s, #2.0
    nn_cx fdiv, 0, 8, 0
    nn_cx fsub, 0, 17, 0
    nn_reload 4
    stp q0, q1, [sp]
    stp q2, q3, [sp, #32]
    nn_xx fmul, 0, 4, 4
    nn_fill 8, 29
    nn_cx fmla, 8, 30, 0
    nn_fill 12, 28
    nn_xx fmla, 12, 8, 0
    nn_fill 8, 27
    nn_xx fmla, 8, 12, 0
    nn_fill 12, 26
    nn_xx fmla, 12, 8, 0
    nn_xx fmul, 0, 0, 4
    nn_copy 8, 4
    nn_copy 9, 5
    nn_copy 10, 6
    nn_copy 11, 7
    nn_xx fmla, 8, 12, 0
    nn_cx facgt, 0, 31, 4
    ldp q12, q13, [sp]
    ldp q14, q15, [sp, #32]
    nn_select 0, 8, 12
    nn_select 1, 9, 13
    nn_select 2, 10, 14
    nn_select 3, 11, 15
    movi v12.4s, #0x80, lsl #24
    nn_one_bits bit, 0, 4, 12
    nn_one_bits bit, 1, 5, 12
    nn_one_bits bit, 2, 6, 12
    nn_one_bits bit, 3, 7, 12
    .endm
    .macro nn_select d, a, b
    nn_one_bits bsl, \d, \a, \b
    .endm

    .macro nn_gelu_constants
    add x10, x9, #68
    nn_spread 26
    nn_spread 27
    movi v28.4s, #0
    .endm
// 꼬리 확률의 `exp(-x²/2)`를 스택에 두고 `t·p(t)`를 계산한다.
    .macro nn_gelu_body
    nn_xx fmul, 0, 0, 0
    nn_xc fmul, 0, 0, 27
    nn_x fneg, 0, 0
    nn_exp_body
    stp q0, q1, [sp]
    stp q2, q3, [sp, #32]
    nn_reload 4
    nn_x fabs, 4, 4
    nn_fill 8, 17
    nn_xc fmla, 8, 4, 26
    nn_cx fdiv, 8, 17, 8
    add x10, x9, #108
    nn_previous 0
    nn_previous 12
    nn_xx fmla, 12, 0, 8
    nn_previous 0
    nn_xx fmla, 0, 12, 8
    nn_previous 12
    nn_xx fmla, 12, 0, 8
    nn_previous 0
    nn_xx fmla, 0, 12, 8
    nn_previous 12
    nn_xx fmla, 12, 0, 8
    nn_previous 0
    nn_xx fmla, 0, 12, 8
    nn_previous 12
    nn_xx fmla, 12, 0, 8
    nn_xx fmul, 12, 12, 8
    ldp q8, q9, [sp]
    ldp q10, q11, [sp, #32]
    nn_xx fmul, 8, 8, 12
    nn_reload 0
    nn_xc fmax, 0, 0, 28
    nn_xx fmls, 0, 4, 8
    .endm
// [x10]의 상수를 네 레지스터에 읽고 앞의 상수로 간다.
    .macro nn_previous d
    nn_next \d
    sub x10, x10, #8
    .endm

    .macro nn_save
    stp d8, d9, [sp, #-128]!
    stp d10, d11, [sp, #16]
    stp d12, d13, [sp, #32]
    stp d14, d15, [sp, #48]
    sub sp, sp, #64
    .endm
    .macro nn_restore
    add sp, sp, #64
    ldp d10, d11, [sp, #16]
    ldp d12, d13, [sp, #32]
    ldp d14, d15, [sp, #48]
    ldp d8, d9, [sp], #128
    .endm
    .macro nn_no_constants
    .endm
    .macro nn_unary name, constants, body
    nn_begin \name
    cbz x0, 2f
    nn_save
    nn_exp_constants
    \constants
1:  nn_reload 0
    \body
    stp q0, q1, [x2], #32
    stp q2, q3, [x2], #32
    add x1, x1, #64
    subs x0, x0, #1
    b.ne 1b
    nn_restore
2:  ret
    nn_end \name
    .endm
    nn_unary nn_exp, nn_no_constants, nn_exp_body
    nn_unary nn_sigmoid, nn_no_constants, nn_sigmoid_body
    nn_unary nn_silu, nn_no_constants, nn_silu_body
    nn_unary nn_tanh, nn_tanh_constants, nn_tanh_body
    nn_unary nn_gelu, nn_gelu_constants, nn_gelu_body
    nn_unary nn_gelu_tanh, nn_gelu_tanh_constants, nn_gelu_tanh_body

    nn_begin nn_exp_sum
    dup v26.4s, v0.s[0]
    dup v27.4s, v1.s[0]
    movi v28.4s, #0
    cbz x0, 2f
    nn_save
    nn_exp_constants
1:  nn_reload 0
    nn_xc fsub, 0, 0, 26
    nn_xc fmul, 0, 0, 27
    nn_exp_body
    .irp i, 0, 1, 2, 3
    nn_one3 fadd, 28, 28, \i
    .endr
    stp q0, q1, [x1], #32
    stp q2, q3, [x1], #32
    subs x0, x0, #1
    b.ne 1b
    nn_restore
2:  faddp v28.4s, v28.4s, v28.4s
    faddp s0, v28.2s
    ret
    nn_end nn_exp_sum
    .noaltmacro

// ---- fp16 변환 ----
    nn_begin nn_f16_to_f32
    cbz x0, 2f
1:  ldr d0, [x1], #8
    fcvtl v0.4s, v0.4h
    str q0, [x2], #16
    subs x0, x0, #1
    b.ne 1b
2:  ret
    nn_end nn_f16_to_f32

    nn_begin nn_f32_to_f16
    cbz x0, 2f
1:  ldr q0, [x1], #16
    fcvtn v0.4h, v0.4s
    str d0, [x2], #8
    subs x0, x0, #1
    b.ne 1b
2:  ret
    nn_end nn_f32_to_f16
    .text
    "#,
    constants = sym CONSTANTS,
    zeros = sym ZEROS,
);
