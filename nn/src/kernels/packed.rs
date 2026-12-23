//! 계산하기 좋게 다시 놓은 8비트 가중치.
//!
//! # 형식 `q8x8`
//!
//! 가중치는 출력의 크기(`rows`) × 입력의 크기(`cols`)인 행렬이다. 출력 행 8개가 panel 하나이고, panel 안에서는 입력
//! 32개가 block 하나다. 파일에는 panel 0의 block을 모두 적은 뒤 panel 1의 block을 적는다. 모든 값은 little endian이다.
//!
//! ```text
//! block(272바이트)
//!   0..16    fp16 배율 8개: 행 0, 행 1, ..., 행 7
//!   16..272  i8 256개: 묶음 4개. 묶음 하나는 입력 8개에 대한 행 0의 8바이트, 행 1의 8바이트, ..., 행 7의 8바이트
//! ```
//!
//! 값은 `배율 × i8`이다. 입력 `c`, 행 `r`의 i8은 block의 `16 + (c % 32 / 8) × 64 + (r % 8) × 8 + c % 8` 바이트에 있다.
//! 행이 8의 배수가 아니거나 입력이 32의 배수가 아니면 남는 자리의 배율과 값은 0이다. 전체 크기는
//! `ceil(rows / 8) × ceil(cols / 32) × 272`바이트이고, 시작 주소는 16바이트로 정렬한다.
//!
//! 8바이트씩 번갈아 놓으면 `smmla`가 두 행을 레지스터 하나로 읽고, `sdot`도 같은 배치를 그대로 쓴다. panel 하나를
//! 읽는 동안 주소가 이어지므로 메모리를 한 줄로만 읽는다.
//!
//! 4비트 가중치는 같은 배치에서 i8 256개만 128바이트로 바꾼다. 바이트의 아래 4비트에 묶음 `g`(0, 1), 위 4비트에
//! 묶음 `g + 2`의 값을 2의 보수로 적으면 `shl`과 `and` 한 번씩으로 묶음 두 개가 나오고, 뒤의 계산은 8비트와 같다.
//! GGUF의 Q4_K처럼 최솟값이 있는 형식은 배율 뒤에 fp16 최솟값 8개를 더 적고, 양자화한 입력에 block의 합을 더 둔다.

/// 배율 하나를 함께 쓰는 입력의 수. ggml의 Q8_0과 같다.
pub const BLOCK: usize = 32;
/// panel 하나에 든 출력 행의 수.
pub const PANEL: usize = 8;
/// panel에서 입력 32개가 차지하는 바이트.
pub const PANEL_BLOCK: usize = PANEL * 2 + PANEL * BLOCK;

/// `rows` × `cols` 행렬이 차지하는 바이트.
pub const fn size(rows: usize, cols: usize) -> usize {
    rows.div_ceil(PANEL) * cols.div_ceil(BLOCK) * PANEL_BLOCK
}

/// block 안에서 행 `lane`, 입력 `c`의 i8이 있는 자리.
pub const fn at(lane: usize, c: usize) -> usize {
    PANEL * 2 + c / 8 * 64 + lane * 8 + c % 8
}

/// 값 32개의 배율(fp16의 비트)과 i8을 block의 행 `lane`에 적는다.
pub fn write(block: &mut [u8], lane: usize, scale: u16, values: &[i8; BLOCK]) {
    block[lane * 2..][..2].copy_from_slice(&scale.to_le_bytes());
    for (group, values) in values.as_chunks::<8>().0.iter().enumerate() {
        block[at(lane, group * 8)..][..8].copy_from_slice(&values.map(i8::cast_unsigned));
    }
}
