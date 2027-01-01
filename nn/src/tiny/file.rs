//! TinyASR의 모델 파일(TZF). 설정, 글로 된 설정, 텐서, 토큰의 글이 차례로 있다.

use std::{collections::HashMap, ops::Range};

use crate::{
    Result,
    kernels::{
        Matrix, Packing, Pool, Source,
        vec::{f16_to_f32, f32_to_f16},
    },
};

/// 우리 커널이 배율 하나를 쓰는 값의 수.
const BLOCK: usize = 32;

struct Tensor {
    shape: Vec<usize>,
    values: Values,
}

enum Values {
    Floats(Range<usize>),
    /// 정수와, `group`개마다 하나인 배율. 4비트는 8을 더한 값 두 개가 한 바이트에 있고 앞의 것이 아래쪽이다.
    Digits {
        four_bits: bool,
        group: usize,
        /// 저장된 한 행의 값의 수. 묶음의 크기에 맞춰 끝을 채워 두어 실제 열보다 많을 수 있다.
        stored: usize,
        /// 배율이 half인지 여부. 아니면 f32다.
        halves: bool,
        digits: Range<usize>,
        scales: Range<usize>,
    },
}

pub struct File {
    bytes: Vec<u8>,
    numbers: HashMap<String, i32>,
    texts: HashMap<String, String>,
    tensors: HashMap<String, Tensor>,
    /// 토큰마다의 글. 낱말의 첫 토큰은 `▁`로 시작한다.
    pub pieces: Vec<String>,
}

/// 파일을 앞에서부터 읽는다.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip(&mut self, len: usize) -> Result<Range<usize>> {
        let end =
            self.at.checked_add(len).filter(|end| *end <= self.bytes.len()).ok_or("the model file is cut short")?;
        Ok(std::mem::replace(&mut self.at, end)..end)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let range = self.skip(N)?;
        Ok(self.bytes[range].try_into()?)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn size(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.array()?) as usize)
    }

    fn text(&mut self) -> Result<String> {
        let len = u16::from_le_bytes(self.array()?).into();
        let range = self.skip(len)?;
        Ok(std::str::from_utf8(&self.bytes[range])?.to_owned())
    }

    fn align(&mut self) -> Result<()> {
        self.skip(self.at.next_multiple_of(4) - self.at)?;
        Ok(())
    }
}

impl File {
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let mut r = Reader { bytes: &bytes, at: 0 };
        // 넷째 글자는 판의 번호다. 여기에서 읽는 것은 두 판이 같다.
        if !matches!(&r.array()?, b"TZF3" | b"TZF7") {
            return Err("unsupported TinyASR model file".into());
        }
        let (mut numbers, mut texts, mut tensors) = (HashMap::new(), HashMap::new(), HashMap::new());
        for _ in 0..r.size()? {
            numbers.insert(r.text()?, i32::from_le_bytes(r.array()?));
        }
        for _ in 0..r.size()? {
            texts.insert(r.text()?, r.text()?);
        }
        for _ in 0..r.size()? {
            let name = r.text()?;
            let is_integer = r.byte()? == 1;
            let shape = (0..r.byte()?).map(|_| r.size()).collect::<Result<Vec<_>>>()?;
            let too_large = || format!("{name} is too large");
            let count = shape.iter().try_fold(1usize, |a, b| a.checked_mul(*b)).ok_or_else(too_large)?;
            let values = if is_integer {
                let (bits, group, halves) = (r.byte()?, r.size()?, r.byte()? == 1);
                let rows = shape.first().copied().unwrap_or(0);
                if !matches!(bits, 4 | 8) || group == 0 || rows == 0 {
                    return Err(format!("{name} has an unsupported integer layout").into());
                }
                let stored = (count / rows).checked_next_multiple_of(group).ok_or_else(too_large)?;
                let total = stored.checked_mul(rows).ok_or_else(too_large)?;
                r.align()?;
                let digits = r.skip(if bits == 4 { total.div_ceil(2) } else { total })?;
                r.align()?;
                let scales = r.skip((total / group).checked_mul(if halves { 2 } else { 4 }).ok_or_else(too_large)?)?;
                Values::Digits { four_bits: bits == 4, group, stored, halves, digits, scales }
            } else {
                r.align()?;
                Values::Floats(r.skip(count.checked_mul(4).ok_or_else(too_large)?)?)
            };
            tensors.insert(name, Tensor { shape, values });
        }
        let pieces = (0..r.size()?).map(|_| r.text()).collect::<Result<_>>()?;
        Ok(Self { bytes, numbers, texts, tensors, pieces })
    }

    pub fn number(&self, name: &str) -> Result<usize> {
        let value = self.numbers.get(name).ok_or_else(|| format!("the model file has no {name}"))?;
        Ok(usize::try_from(*value)?)
    }

    pub fn setting(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(String::as_str)
    }

    pub fn has(&self, name: &str) -> bool {
        self.tensors.contains_key(name)
    }

    /// 값이 `rows` × `cols`개인 텐서.
    fn tensor(&self, name: &str, rows: usize, cols: usize) -> Result<&Tensor> {
        let tensor = self.tensors.get(name).ok_or_else(|| format!("the model file has no {name}"))?;
        let count: usize = tensor.shape.iter().product();
        // 값 하나는 차원 없이 저장되기도 한다.
        if tensor.shape.first().copied().unwrap_or(1) != rows || count != rows * cols {
            return Err(format!("{name} has shape {:?}, expected {rows} x {cols}", tensor.shape).into());
        }
        Ok(tensor)
    }

    /// 첫 차원의 크기.
    pub fn rows(&self, name: &str) -> Result<usize> {
        let tensor = self.tensors.get(name).ok_or_else(|| format!("the model file has no {name}"))?;
        tensor.shape.first().copied().ok_or_else(|| format!("{name} has no dimensions").into())
    }

    /// `[rows][cols]`의 값. 정수이면 f32로 되돌린다.
    pub fn floats(&self, name: &str, rows: usize, cols: usize) -> Result<Vec<f32>> {
        Ok(match &self.tensor(name, rows, cols)?.values {
            Values::Floats(range) => {
                self.bytes[range.clone()].as_chunks().0.iter().map(|x| f32::from_le_bytes(*x)).collect()
            }
            Values::Digits { four_bits, group, stored, halves, digits, scales } => {
                let digits = &self.bytes[digits.clone()];
                let digit = |i: usize| match four_bits {
                    true => f32::from(digits[i / 2] >> (i % 2 * 4) & 15) - 8.0,
                    false => f32::from(digits[i].cast_signed()),
                };
                let places = (0..rows).flat_map(|row| row * stored..row * stored + cols);
                places.map(|i| digit(i) * self.scale(scales, *halves, i / group)).collect()
            }
        })
    }

    fn scale(&self, scales: &Range<usize>, halves: bool, index: usize) -> f32 {
        let scales = &self.bytes[scales.clone()];
        match halves {
            true => f16_to_f32(u16::from_le_bytes(scales.as_chunks().0[index])),
            false => f32::from_le_bytes(scales.as_chunks().0[index]),
        }
    }

    pub fn scalar(&self, name: &str) -> Result<f32> {
        let value = self.floats(name, 1, 1)?[0];
        if value.is_finite() { Ok(value) } else { Err(format!("{name} is not finite").into()) }
    }

    /// [`matrix`](Self::matrix)로 놓을 수 있는 텐서인지 여부. 정수이고, 끝을 채우지 않았고, 묶음이 커널의 것으로 나뉘어야 한다.
    pub fn is_packable(&self, name: &str) -> bool {
        let fits = |tensor: &Tensor| match &tensor.values {
            Values::Digits { group, stored, .. } => {
                let cols = tensor.shape[1..].iter().product::<usize>();
                *stored == cols && cols.is_multiple_of(BLOCK) && group.is_multiple_of(BLOCK)
            }
            Values::Floats(_) => false,
        };
        self.tensors.get(name).is_some_and(fits)
    }

    /// 정수로 저장된 가중치를 커널이 읽는 순서로 놓는다. 값은 바꾸지 않고, 배율이 f32이면 커널이 읽는 half로 바꾼다. 입력의 순서를 바꿔야 하면
    /// `order`가 새 자리마다 원래 자리를 알려 준다. 순서를 바꾸는 것은 한 행이 배율 하나를 쓰는 8비트 가중치만 된다.
    pub fn matrix(
        &self,
        pool: &mut Pool,
        name: &str,
        rows: usize,
        cols: usize,
        order: Option<&dyn Fn(usize) -> usize>,
    ) -> Result<Matrix> {
        let Values::Digits { four_bits, group, halves, digits, scales, .. } = &self.tensor(name, rows, cols)?.values
        else {
            return Err(format!("{name} is not stored as integers").into());
        };
        if !self.is_packable(name) || order.is_some() && (*four_bits || *group != cols) {
            return Err(format!("{name} has an unsupported integer layout").into());
        }
        let digits = &self.bytes[digits.clone()];
        let mut blocks = Vec::with_capacity(rows * cols / BLOCK * (2 + BLOCK));
        for start in (0..rows * cols).step_by(BLOCK) {
            blocks.extend(f32_to_f16(self.scale(scales, *halves, start / group)).to_le_bytes());
            if *four_bits {
                // 한 바이트의 아래쪽에 앞의 16개를, 위쪽에 뒤의 16개를 놓는다.
                let digit = |i: usize| digits[(start + i) / 2] >> ((start + i) % 2 * 4) & 15;
                blocks.extend((0..16).map(|i| digit(i) | digit(i + 16) << 4));
            } else if let Some(order) = order {
                let row = start / cols * cols;
                blocks.extend((start - row..start - row + BLOCK).map(|i| digits[row + order(i)]));
            } else {
                blocks.extend_from_slice(&digits[start..start + BLOCK]);
            }
        }
        let (packing, source) = match four_bits {
            true => (Packing::S4, Source::Q4_0(&blocks)),
            false => (Packing::Q8, Source::Q8_0(&blocks)),
        };
        Matrix::pack_as(packing, pool, cols, &[(rows, source)])
    }
}
