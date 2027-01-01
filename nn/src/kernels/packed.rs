//! 계산하기 좋게 다시 놓은 가중치.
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
//! # 형식 `q4x8`
//!
//! panel과 block의 크기와 순서는 `q8x8`과 같고 block이 160바이트다. 값은 `배율 × q + 최솟값`이고 q는 0~15다. GGUF의
//! Q4_K에서 잃는 것 없이 옮긴다. 다만 배율과 최솟값은 fp16으로 반올림한다.
//!
//! ```text
//! block(160바이트)
//!   0..16    fp16 배율 8개
//!   16..32   fp16 최솟값 8개
//!   32..160  4비트 값 256개. 바이트의 아래 4비트에 묶음 0과 1, 위 4비트에 묶음 2와 3
//! ```
//!
//! 입력 `c`, 행 `r`의 q는 `32 + (c % 16 / 8) × 64 + (r % 8) × 8 + c % 8` 바이트에 있고, `c % 32`가 16보다 작으면 아래,
//! 아니면 위 4비트다.
//!
//! # 형식 `s4x8`
//!
//! `q4x8`에서 최솟값을 뺀 것이고 block이 144바이트다. 값은 `배율 × (q - 8)`이다. GGUF의 Q4_0에서 잃는 것 없이 옮긴다.
//!
//! ```text
//! block(144바이트)
//!   0..16    fp16 배율 8개
//!   16..144  4비트 값 256개. `q4x8`과 같은 순서
//! ```

/// 파일로 저장한 가중치의 배치를 구별하는 이름. 아래의 배치나 양자화하는 방법을 바꾸면 번호를 올린다. 그러지 않으면 앱을
/// 업데이트한 뒤에 옛 배치로 저장한 파일을 읽는다.
pub const LAYOUT: &str = "q8x8 q4x8 s4x8 1";

/// 배율 하나를 함께 쓰는 입력의 수. ggml의 Q8_0과 같다.
pub const BLOCK: usize = 32;
/// panel 하나에 든 출력 행의 수.
pub const PANEL: usize = 8;
/// 가중치를 놓는 형식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packing {
    /// `q8x8`
    Q8,
    /// `q4x8`
    Q4,
    /// `s4x8`
    S4,
}

/// block 하나의 한 행.
pub struct Lane {
    /// fp16의 비트.
    pub scale: u16,
    /// fp16의 비트. `Q4`에서만 쓴다.
    pub least: u16,
    pub values: [i8; BLOCK],
}

impl Packing {
    /// 파일에 적는 번호.
    pub const fn id(self) -> u32 {
        match self {
            Self::Q8 => 8,
            Self::Q4 => 4,
            Self::S4 => 5,
        }
    }

    pub const fn from_id(id: u32) -> Option<Self> {
        match id {
            8 => Some(Self::Q8),
            4 => Some(Self::Q4),
            5 => Some(Self::S4),
            _ => None,
        }
    }

    /// panel에서 입력 32개가 차지하는 바이트.
    pub const fn block(self) -> usize {
        match self {
            Self::Q8 => PANEL * 2 + PANEL * BLOCK,
            Self::Q4 => PANEL * 4 + PANEL * BLOCK / 2,
            Self::S4 => PANEL * 2 + PANEL * BLOCK / 2,
        }
    }

    /// block에서 값 앞에 있는 배율과 최솟값의 바이트.
    pub(crate) const fn head_bytes(self) -> usize {
        match self {
            Self::Q8 | Self::S4 => PANEL * 2,
            Self::Q4 => PANEL * 4,
        }
    }

    /// `rows` × `cols` 행렬이 차지하는 바이트.
    pub const fn size(self, rows: usize, cols: usize) -> usize {
        rows.div_ceil(PANEL) * cols.div_ceil(BLOCK) * self.block()
    }

    /// 묶음 `group`의 값 8개가 있는 자리와 오른쪽으로 밀 비트 수.
    const fn place(self, lane: usize, group: usize) -> (usize, u32) {
        match self {
            Self::Q8 => (PANEL * 2 + group * 64 + lane * 8, 0),
            Self::Q4 => (PANEL * 4 + group % 2 * 64 + lane * 8, group as u32 / 2 * 4),
            Self::S4 => (PANEL * 2 + group % 2 * 64 + lane * 8, group as u32 / 2 * 4),
        }
    }

    pub fn write(self, block: &mut [u8], lane: usize, from: &Lane) {
        block[lane * 2..][..2].copy_from_slice(&from.scale.to_le_bytes());
        if self == Self::Q4 {
            block[(PANEL + lane) * 2..][..2].copy_from_slice(&from.least.to_le_bytes());
        }
        for (group, values) in from.values.as_chunks::<8>().0.iter().enumerate() {
            let (start, shift) = self.place(lane, group);
            for (byte, value) in block[start..][..8].iter_mut().zip(values) {
                *byte |= value.cast_unsigned() << shift;
            }
        }
    }

    pub fn read(self, block: &[u8], lane: usize) -> Lane {
        let half = |at: usize| u16::from_le_bytes([block[at * 2], block[at * 2 + 1]]);
        let mut values = [0; BLOCK];
        for (group, values) in values.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            let (start, shift) = self.place(lane, group);
            for (value, byte) in values.iter_mut().zip(&block[start..][..8]) {
                *value = if self == Self::Q8 { byte.cast_signed() } else { (byte >> shift & 15).cast_signed() };
            }
        }
        Lane { scale: half(lane), least: if self == Self::Q4 { half(PANEL + lane) } else { 0 }, values }
    }
}
