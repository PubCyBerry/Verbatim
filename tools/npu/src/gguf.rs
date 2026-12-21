//! GGUF 파일에서 설정값과 tensor를 읽는다.
//!
//! 지원하는 tensor 형식은 F32, F16, BF16, Q8_0이다. Q4_K_M처럼 K 계열 양자화가 들어간 tensor는 읽지 못한다.

use std::{collections::HashMap, fs::File, io::Write, path::Path};

use anyhow::{Context, Result, bail, ensure};
use half::{bf16, f16};
use memmap2::Mmap;

const F32: u32 = 0;
const F16: u32 = 1;
const Q8_0: u32 = 8;
const BF16: u32 = 30;

pub struct Gguf {
    map: Mmap,
    values: HashMap<String, Value>,
    /// 파일에 적힌 순서.
    order: Vec<String>,
    tensors: HashMap<String, Info>,
    /// tensor의 목록과 값이 시작하는 위치.
    list: usize,
    data: usize,
    alignment: usize,
}

enum Value {
    Number(f64),
    Text(String),
    Array,
}

struct Info {
    /// 가장 빨리 변하는 축이 앞에 온다.
    dims: Vec<u64>,
    kind: u32,
    /// `data`부터 센 위치.
    offset: usize,
}

/// 마지막 축이 가장 빨리 변하는 값. 축 순서는 torch와 같다.
#[derive(Clone, Debug, PartialEq)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub values: Vec<f32>,
}

impl Tensor {
    pub fn new(shape: &[usize], values: Vec<f32>) -> Self {
        assert_eq!(shape.iter().product::<usize>(), values.len(), "{shape:?}");
        Self { shape: shape.to_vec(), values }
    }

    pub fn reshape(self, shape: &[usize]) -> Self {
        Self::new(shape, self.values)
    }

    /// 첫 축으로 이어 붙인다.
    pub fn concat<const N: usize>(parts: [Self; N]) -> Self {
        let mut shape = parts[0].shape.clone();
        shape[0] = parts.iter().map(|part| part.shape[0]).sum();
        Self::new(&shape, parts.into_iter().flat_map(|part| part.values).collect())
    }
}

impl Gguf {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| path.display().to_string())?;
        // SAFETY: 읽는 동안 파일을 바꾸지 않는다.
        let map = unsafe { Mmap::map(&file) }?;
        Self::parse(map).with_context(|| path.display().to_string())
    }

    fn parse(map: Mmap) -> Result<Self> {
        let mut cursor = Cursor { bytes: &map, at: 0 };
        ensure!(cursor.take()? == *b"GGUF" && cursor.u32()? >= 2, "not a GGUF file of version 2 or later");
        let (n_tensors, n_values) = (cursor.u64()?, cursor.u64()?);
        let mut values = HashMap::new();
        for _ in 0..n_values {
            let (key, kind) = (cursor.string()?, cursor.u32()?);
            values.insert(key, cursor.value(kind)?);
        }
        let list = cursor.at;
        let mut order = Vec::new();
        let mut tensors = HashMap::new();
        for _ in 0..n_tensors {
            let name = cursor.string()?;
            let dims = (0..cursor.u32()?).map(|_| cursor.u64()).collect::<Result<_>>()?;
            let info = Info { dims, kind: cursor.u32()?, offset: cursor.u64()? as usize };
            order.push(name.clone());
            tensors.insert(name, info);
        }
        let alignment = match values.get("general.alignment") {
            Some(Value::Number(alignment)) => *alignment as usize,
            _ => 32,
        };
        let data = cursor.at.next_multiple_of(alignment);
        Ok(Self { map, values, order, tensors, list, data, alignment })
    }

    pub fn number(&self, key: &str) -> Result<f64> {
        match self.values.get(key) {
            Some(Value::Number(value)) => Ok(*value),
            _ => bail!("no number {key} in the GGUF"),
        }
    }

    pub fn size(&self, key: &str) -> Result<usize> {
        self.number(key).map(|value| value as usize)
    }

    pub fn text(&self, key: &str) -> Result<&str> {
        match self.values.get(key) {
            Some(Value::Text(value)) => Ok(value),
            _ => bail!("no text {key} in the GGUF"),
        }
    }

    /// tensor의 값을 f32로 풀어 돌려준다.
    pub fn tensor(&self, name: &str) -> Result<Tensor> {
        self.find(name)?.with_context(|| format!("no tensor {name} in the GGUF"))
    }

    /// 없으면 `None`을 돌려준다.
    pub fn find(&self, name: &str) -> Result<Option<Tensor>> {
        let Some(info) = self.tensors.get(name) else { return Ok(None) };
        let shape: Vec<usize> = info.dims.iter().rev().map(|&dim| dim as usize).collect();
        let count: usize = shape.iter().product();
        let bytes = |size: usize| {
            let start = self.data + info.offset;
            self.map.get(start..start + size).with_context(|| format!("{name}: the file is truncated"))
        };
        let pairs = || Ok::<_, anyhow::Error>(bytes(2 * count)?.as_chunks().0.iter().copied());
        let values = match info.kind {
            F32 => bytes(4 * count)?.as_chunks().0.iter().copied().map(f32::from_le_bytes).collect(),
            F16 => pairs()?.map(|b| f16::from_le_bytes(b).to_f32()).collect(),
            BF16 => pairs()?.map(|b| bf16::from_le_bytes(b).to_f32()).collect(),
            // 값 32개마다 fp16 배율 하나와 int8 32개가 있다.
            Q8_0 => {
                let blocks = bytes(count / 32 * 34)?.as_chunks::<34>().0.iter();
                let block = |block: &[u8; 34]| {
                    let scale = f16::from_le_bytes([block[0], block[1]]).to_f32();
                    <[u8; 32]>::try_from(&block[2..])
                        .expect("the block has 34 bytes")
                        .map(|q| scale * f32::from(q as i8))
                };
                blocks.flat_map(block).collect()
            }
            kind => bail!("{name}: unsupported tensor type {kind}. Use an F32, F16 or Q8_0 GGUF"),
        };
        Ok(Some(Tensor::new(&shape, values)))
    }

    /// encoder의 Q8_0 tensor를 F32로 풀어 쓴 사본을 만들고, 푼 tensor의 수를 돌려준다.
    ///
    /// transcribe.cpp는 Q8_0 가중치와 곱할 때 입력값도 8 bit로 양자화하므로, Q8_0 GGUF로 낸 dump는 같은 가중치를 fp32로
    /// 계산하는 그래프의 출력과 정확히 같지 않다. 이 사본으로 dump를 내면 둘이 같은 계산을 하는지 볼 수 있다.
    pub fn write_f32(&self, path: &Path) -> Result<usize> {
        // tensor가 차지하는 범위는 다음 tensor가 시작하는 곳까지다.
        let mut starts: Vec<usize> = self.tensors.values().map(|info| info.offset).collect();
        starts.push(self.map.len() - self.data);
        starts.sort_unstable();
        let end = |start: usize| starts[starts.partition_point(|&s| s <= start)];

        let mut out = self.map[..self.list].to_vec();
        let mut blobs = Vec::new();
        let (mut offset, mut converted) = (0usize, 0);
        for name in &self.order {
            let Info { dims, kind, offset: start } = &self.tensors[name];
            let (kind, blob) = if *kind == Q8_0 && name.starts_with("enc.") {
                converted += 1;
                (F32, self.tensor(name)?.values.iter().flat_map(|v| v.to_le_bytes()).collect())
            } else {
                (*kind, self.map[self.data + start..self.data + end(*start)].to_vec())
            };
            out.extend((name.len() as u64).to_le_bytes());
            out.extend(name.as_bytes());
            out.extend((dims.len() as u32).to_le_bytes());
            out.extend(dims.iter().flat_map(|dim| dim.to_le_bytes()));
            out.extend(kind.to_le_bytes());
            out.extend((offset as u64).to_le_bytes());
            offset = (offset + blob.len()).next_multiple_of(self.alignment);
            blobs.push(blob);
        }
        let mut file = File::create(path).with_context(|| path.display().to_string())?;
        for mut part in [out].into_iter().chain(blobs) {
            part.resize(part.len().next_multiple_of(self.alignment), 0);
            file.write_all(&part)?;
        }
        Ok(converted)
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn slice(&mut self, len: usize) -> Result<&[u8]> {
        let slice = self.bytes.get(self.at..self.at + len).context("the file is truncated")?;
        self.at += len;
        Ok(slice)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.slice(N)?.try_into()?)
    }

    fn u32(&mut self) -> Result<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64> {
        self.take().map(u64::from_le_bytes)
    }

    fn string(&mut self) -> Result<String> {
        let len = self.u64()? as usize;
        Ok(String::from_utf8_lossy(self.slice(len)?).into_owned())
    }

    fn value(&mut self, kind: u32) -> Result<Value> {
        Ok(Value::Number(match kind {
            0 | 7 => u8::from_le_bytes(self.take()?).into(),
            1 => i8::from_le_bytes(self.take()?).into(),
            2 => u16::from_le_bytes(self.take()?).into(),
            3 => i16::from_le_bytes(self.take()?).into(),
            4 => self.u32()?.into(),
            5 => i32::from_le_bytes(self.take()?).into(),
            6 => f32::from_le_bytes(self.take()?).into(),
            8 => return Ok(Value::Text(self.string()?)),
            9 => {
                let (item, count) = (self.u32()?, self.u64()?);
                (0..count).try_for_each(|_| self.value(item).map(drop))?;
                return Ok(Value::Array);
            }
            10 => self.u64()? as f64,
            11 => i64::from_le_bytes(self.take()?) as f64,
            12 => f64::from_le_bytes(self.take()?),
            _ => bail!("unknown metadata type {kind}"),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn text(out: &mut Vec<u8>, text: &str) {
        out.extend((text.len() as u64).to_le_bytes());
        out.extend(text.as_bytes());
    }

    /// Q8_0인 `enc.a` [32, 2], F16인 `enc.b` [3], Q8_0인 `dec.a` [32].
    fn sample() -> Vec<u8> {
        let mut out = b"GGUF".to_vec();
        out.extend(3u32.to_le_bytes());
        out.extend([3u64, 3].iter().flat_map(|n| n.to_le_bytes()));
        text(&mut out, "general.architecture");
        out.extend(8u32.to_le_bytes());
        text(&mut out, "cohere_v2");
        text(&mut out, "tokens");
        out.extend([9u32, 8].iter().flat_map(|n| n.to_le_bytes()));
        out.extend(2u64.to_le_bytes());
        text(&mut out, "a");
        text(&mut out, "b");
        text(&mut out, "scale");
        out.extend(6u32.to_le_bytes());
        out.extend(0.5f32.to_le_bytes());
        for (name, dims, kind, offset) in
            [("enc.a", vec![32u64, 2], Q8_0, 0u64), ("enc.b", vec![3], F16, 96), ("dec.a", vec![32], Q8_0, 128)]
        {
            text(&mut out, name);
            out.extend((dims.len() as u32).to_le_bytes());
            out.extend(dims.iter().flat_map(|dim| dim.to_le_bytes()));
            out.extend(kind.to_le_bytes());
            out.extend(offset.to_le_bytes());
        }
        out.resize(out.len().next_multiple_of(32), 0);
        let data = out.len();
        for scale in [1.0f32, -2.0] {
            out.extend(f16::from_f32(scale).to_le_bytes());
            out.extend((0..32).map(|i| (i - 16) as i8 as u8));
        }
        out.resize(data + 96, 0);
        out.extend([0.25f32, 1.5, -3.0].iter().flat_map(|&v| f16::from_f32(v).to_le_bytes()));
        out.resize(data + 128, 0);
        out.extend(f16::from_f32(1.0).to_le_bytes());
        out.extend([7u8; 32]);
        out
    }

    #[test]
    fn values_and_tensors_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.gguf");
        fs::write(&path, sample()).unwrap();
        let gguf = Gguf::open(&path).unwrap();
        assert_eq!(gguf.text("general.architecture").unwrap(), "cohere_v2");
        assert_eq!(gguf.number("scale").unwrap(), 0.5);
        assert!(gguf.number("tokens").is_err());
        let a = gguf.tensor("enc.a").unwrap();
        assert_eq!(a.shape, [2, 32]);
        assert_eq!([a.values[0], a.values[31], a.values[32], a.values[63]], [-16.0, 15.0, 32.0, -30.0]);
        assert_eq!(gguf.tensor("enc.b").unwrap().values, [0.25, 1.5, -3.0]);
        assert!(gguf.find("enc.c").unwrap().is_none());
    }

    #[test]
    fn the_copy_has_the_same_values_with_the_encoder_in_f32() {
        let dir = tempfile::tempdir().unwrap();
        let (path, copy) = (dir.path().join("model.gguf"), dir.path().join("copy.gguf"));
        fs::write(&path, sample()).unwrap();
        let gguf = Gguf::open(&path).unwrap();
        assert_eq!(gguf.write_f32(&copy).unwrap(), 1);
        let copy = Gguf::open(&copy).unwrap();
        assert_eq!(copy.order, gguf.order);
        assert_eq!(copy.text("general.architecture").unwrap(), "cohere_v2");
        assert_eq!(["enc.a", "enc.b", "dec.a"].map(|name| copy.tensors[name].kind), [F32, F16, Q8_0]);
        for name in &gguf.order {
            assert_eq!(copy.tensor(name).unwrap(), gguf.tensor(name).unwrap());
        }
    }
}
