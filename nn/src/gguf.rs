//! GGUF 파일 읽기. 파일을 메모리에 연결해 두고 필요한 부분만 읽는다.

use std::{collections::HashMap, fs::File, ops::Range, path::Path, sync::Arc};

use memmap2::Mmap;

use crate::{
    Error, Result,
    kernels::{Matrix, Packing, Pool, Source},
    prefix::Place,
    store::{Store, Unsaved},
};

/// 텐서 데이터를 맞추는 기본 단위. 파일이 `general.alignment`로 바꿀 수 있다.
const ALIGNMENT: usize = 32;

/// 메타데이터의 값. 배열은 원소의 형식과 파일 안의 위치만 기억한다.
#[derive(Clone, Debug)]
enum Value {
    U64(u64),
    I64(i64),
    F64(f64),
    Bool(bool),
    Text(Range<usize>),
    Array { kind: u32, len: usize, data: Range<usize> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    F32,
    F16,
    Q4_0,
    Q8_0,
    Q4K,
    Q5K,
    Q6K,
}

impl Kind {
    fn from_id(id: u32) -> Option<Self> {
        Some(match id {
            0 => Self::F32,
            1 => Self::F16,
            2 => Self::Q4_0,
            8 => Self::Q8_0,
            12 => Self::Q4K,
            13 => Self::Q5K,
            14 => Self::Q6K,
            _ => return None,
        })
    }

    /// 한 블록의 값 수와 바이트 수.
    fn block(self) -> (usize, usize) {
        match self {
            Self::F32 => (1, 4),
            Self::F16 => (1, 2),
            Self::Q4_0 => (32, 18),
            Self::Q8_0 => (32, 34),
            Self::Q4K => (256, 144),
            Self::Q5K => (256, 176),
            Self::Q6K => (256, 210),
        }
    }
}

/// 파일에 저장된 텐서. `shape`는 GGUF의 순서라 메모리에서 이어지는 축이 먼저다.
#[derive(Clone, Debug)]
pub struct Tensor {
    pub kind: Kind,
    pub shape: Vec<usize>,
    data: Range<usize>,
}

pub struct Gguf {
    map: Arc<Mmap>,
    values: HashMap<String, Value>,
    tensors: HashMap<String, Tensor>,
    /// 다시 놓은 가중치를 두는 곳.
    store: Option<Arc<Store>>,
}

impl Gguf {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        // SAFETY: 앱은 받은 모델 파일을 고치지 않는다.
        let map = Arc::new(unsafe { Mmap::map(&file)? });
        let mut reader = Reader { bytes: &map, at: 0 };
        if reader.take(4)? != b"GGUF" || reader.u32()? != 3 {
            return Err("not a GGUF v3 file".into());
        }
        let (tensor_count, value_count) = (reader.size()?, reader.size()?);

        let mut values = HashMap::new();
        for _ in 0..value_count {
            let key = reader.text()?;
            let key = std::str::from_utf8(&map[key])?.to_owned();
            let kind = reader.u32()?;
            values.insert(key, reader.value(kind)?);
        }

        let mut infos = Vec::new();
        for _ in 0..tensor_count {
            let name = reader.text()?;
            let name = std::str::from_utf8(&map[name])?.to_owned();
            let dimensions = reader.u32()?;
            let shape = (0..dimensions.min(4)).map(|_| reader.size()).collect::<Result<Vec<_>>>()?;
            let id = reader.u32()?;
            let kind = Kind::from_id(id).ok_or_else(|| format!("{name}: unsupported tensor type {id}"))?;
            infos.push((name, kind, shape, reader.size()?));
        }

        let alignment = match values.get("general.alignment") {
            Some(Value::U64(value)) => usize::try_from(*value)?.max(1),
            _ => ALIGNMENT,
        };
        let base = reader.at.next_multiple_of(alignment);
        let mut tensors = HashMap::new();
        for (name, kind, shape, offset) in infos {
            let (values, bytes) = kind.block();
            let count =
                shape.iter().try_fold(1usize, |count, &size| count.checked_mul(size)).ok_or("tensor too large")?;
            let start = base.checked_add(offset).ok_or("tensor offset too large")?;
            let end = (count / values).checked_mul(bytes).and_then(|size| start.checked_add(size));
            let end = end.filter(|&end| end <= map.len() && count.is_multiple_of(values));
            let end = end.ok_or_else(|| format!("{name}: the tensor does not fit in the file"))?;
            tensors.insert(name, Tensor { kind, shape, data: start..end });
        }
        Ok(Self { map, values, tensors, store: None })
    }

    /// `store`가 있으면 [`with_store`](Self::with_store)처럼 연다.
    pub fn open_stored(path: &Path, store: Option<&Path>) -> Result<Self> {
        let gguf = Self::open(path)?;
        Ok(match store {
            Some(dir) => gguf.with_store(path, dir),
            None => gguf,
        })
    }

    /// 다시 놓은 가중치를 `dir`에서 찾아 쓰고, 없으면 [`unsaved`](Self::unsaved)로 저장할 수 있게 한다. `path`는 이 모델의 파일이다.
    pub fn with_store(mut self, path: &Path, dir: &Path) -> Self {
        self.store = Store::open(path, dir).ok().map(Arc::new);
        self
    }

    /// 다시 놓은 가중치를 만드는 대로 저장한다. [`with_store`](Self::with_store) 다음에, 부분을 열기 전에 부른다.
    ///
    /// 처음 열 때 메모리에는 행렬 하나만 놓이는 대신 파일을 쓰는 만큼 오래 걸린다. 연 뒤에 [`unsaved`](Self::unsaved)를
    /// 저장해야 다음에 쓸 수 있고, 다시 열 필요는 없다.
    pub fn save_while_loading(mut self) -> Self {
        if let Some(store) = self.store.as_mut().and_then(Arc::get_mut) {
            store.save_while_loading();
        }
        self
    }

    /// 모델의 한 부분을 연다. `load`가 읽는 행렬은 `part`라는 파일 하나에 함께 저장한다.
    pub fn part<T>(&self, part: &'static str, pool: &mut Pool, load: impl FnOnce(&mut Pool) -> Result<T>) -> Result<T> {
        let Some(store) = &self.store else { return load(pool) };
        store.begin(part, pool);
        let loaded = load(pool);
        store.end(loaded.is_ok());
        loaded
    }

    /// 읽어 둔 지시문의 상태를 두는 곳. 가중치를 두는 폴더가 없으면 `None`.
    pub(crate) fn place(&self) -> Option<Place<'_>> {
        self.store.as_ref().map(|store| store.place())
    }

    /// 파일에 없어서 메모리에 놓은 가중치. 한 번만 돌려준다.
    pub fn unsaved(&self) -> Option<Unsaved> {
        self.store.as_ref()?.unsaved()
    }

    /// 앞서 물은 뒤에 저장이 끝난 부분. 다시 열면 메모리 대신 파일을 쓴다.
    pub fn take_saved(&self) -> Vec<&'static str> {
        self.store.as_ref().map(|store| store.take_saved()).unwrap_or_default()
    }

    /// 다시 놓은 가중치 가운데 파일에서 읽은 것을 프로세스의 메모리에서 뺀다. 쓰면 다시 읽는다.
    pub fn release_packed(&self) {
        if let Some(store) = &self.store {
            store.release();
        }
    }

    /// 읽은 부분을 프로세스의 메모리에서 뺀다. 다시 읽으면 운영체제가 파일에서 가져온다.
    ///
    /// 가중치를 다시 놓은 뒤에는 원본이 필요 없는데, 그대로 두면 앱이 쓰는 메모리로 잡힌다.
    pub fn release(&self) {
        // SAFETY: 파일을 읽기 전용으로 연결했으므로 버린 page는 다음에 읽을 때 같은 내용으로 돌아온다.
        #[cfg(unix)]
        let _ = unsafe { self.map.unchecked_advise(memmap2::UncheckedAdvice::DontNeed) };
    }

    fn value(&self, key: &str) -> Result<&Value> {
        self.values.get(key).ok_or_else(|| format!("missing metadata: {key}").into())
    }

    pub fn size(&self, key: &str) -> Result<usize> {
        match self.value(key)? {
            Value::U64(value) => Ok(usize::try_from(*value)?),
            Value::I64(value) => Ok(usize::try_from(*value)?),
            _ => Err(wrong(key)),
        }
    }

    pub fn id(&self, key: &str) -> Result<u32> {
        Ok(u32::try_from(self.size(key)?)?)
    }

    pub fn f32(&self, key: &str) -> Result<f32> {
        match self.value(key)? {
            Value::F64(value) => Ok(*value as f32),
            _ => Err(wrong(key)),
        }
    }

    pub fn flag(&self, key: &str) -> Result<bool> {
        match self.value(key)? {
            Value::Bool(value) => Ok(*value),
            _ => Err(wrong(key)),
        }
    }

    pub fn text(&self, key: &str) -> Result<&str> {
        match self.value(key)? {
            Value::Text(range) => Ok(std::str::from_utf8(&self.map[range.clone()])?),
            _ => Err(wrong(key)),
        }
    }

    pub fn texts(&self, key: &str) -> Result<Vec<&str>> {
        let Value::Array { kind: 8, len, data } = self.value(key)? else { return Err(wrong(key)) };
        let mut reader = Reader { bytes: &self.map, at: data.start };
        (0..*len).map(|_| Ok(std::str::from_utf8(&self.map[reader.text()?])?)).collect()
    }

    /// 32비트 정수 배열.
    pub fn integers(&self, key: &str) -> Result<Vec<i32>> {
        let Value::Array { kind: 4 | 5, data, .. } = self.value(key)? else { return Err(wrong(key)) };
        Ok(self.map[data.clone()].as_chunks().0.iter().copied().map(i32::from_le_bytes).collect())
    }

    /// 8비트 정수나 참과 거짓의 배열.
    pub fn bytes(&self, key: &str) -> Result<&[u8]> {
        let Value::Array { kind: 0 | 1 | 7, data, .. } = self.value(key)? else { return Err(wrong(key)) };
        Ok(&self.map[data.clone()])
    }

    pub fn tensor(&self, name: &str) -> Result<&Tensor> {
        self.tensors.get(name).ok_or_else(|| format!("missing tensor: {name}").into())
    }

    /// 모양이 `shape`인 텐서를 행렬의 원본으로 읽는다.
    pub fn source(&self, name: &str, shape: &[usize]) -> Result<Source<'_>> {
        let tensor = self.tensor(name)?;
        if tensor.shape != shape {
            return Err(format!("{name}: expected the shape {shape:?}, found {:?}", tensor.shape).into());
        }
        source(tensor.kind, &self.map[tensor.data.clone()]).ok_or_else(|| format!("{name}: misaligned tensor").into())
    }

    /// 복사하지 않고 파일에서 바로 읽는 텐서. 메모리가 모자라면 운영체제가 버리고 파일에서 다시 읽는다.
    pub fn table(&self, name: &str, shape: &[usize]) -> Result<Table> {
        self.source(name, shape)?;
        let Tensor { kind, data, .. } = self.tensor(name)?;
        let cols = shape.first().copied().unwrap_or(0);
        if kind.block().0 > 32 && !cols.is_multiple_of(kind.block().0) {
            return Err(format!("{name}: a row does not end at a block").into());
        }
        // 띄엄띄엄 읽으므로 운영체제가 뒤를 미리 읽지 않게 한다.
        #[cfg(unix)]
        let _ = self.map.advise_range(memmap2::Advice::Random, data.start, data.len());
        Ok(Table { map: self.map.clone(), kind: *kind, data: data.clone(), cols })
    }

    /// [`Table::halves`]로 읽을 f16 텐서.
    pub fn half_table(&self, name: &str, shape: &[usize]) -> Result<Table> {
        let table = self.table(name, shape)?;
        let is_aligned = self.map[table.data.clone()].as_ptr().cast::<u16>().is_aligned();
        if table.kind == Kind::F16 && is_aligned {
            Ok(table)
        } else {
            Err(format!("{name}: expected an f16 tensor").into())
        }
    }

    /// 입력이 `cols`개인 행렬. `parts`는 (출력의 수, 텐서 이름)이고 위에서 아래로 이어 붙인다.
    pub fn matrix(&self, pool: &mut Pool, cols: usize, parts: &[(usize, String)]) -> Result<Matrix> {
        let name = parts.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(" ");
        let sources = parts.iter().map(|(rows, name)| Ok((*rows, self.source(name, &[cols, *rows])?)));
        self.pack(pool, name, cols, &sources.collect::<Result<Vec<_>>>()?)
    }

    /// 텐서를 그대로 쓰지 않는 행렬. `name`은 저장한 파일에서 찾을 이름이고 모델 안에서 하나뿐이어야 한다.
    pub fn pack(&self, pool: &mut Pool, name: String, cols: usize, sources: &[(usize, Source)]) -> Result<Matrix> {
        if let Some(matrix) = self.packed(&name, cols, sources) {
            return Ok(matrix);
        }
        let matrix = Matrix::pack(pool, cols, sources)?;
        let Some(store) = &self.store else { return Ok(matrix) };
        let matrix = store.add(name, matrix);
        if store.is_writing() {
            // 원본도 다 읽은 만큼 메모리에 쌓이지 않게 한다.
            self.release();
        }
        Ok(matrix)
    }

    fn packed(&self, name: &str, cols: usize, sources: &[(usize, Source)]) -> Option<Matrix> {
        let rows = sources.iter().map(|(rows, _)| rows).sum();
        self.store.as_ref()?.find(name, Packing::of(sources), rows, cols)
    }

    /// 모양이 `shape`인 f32 텐서.
    pub fn floats(&self, name: &str, shape: &[usize]) -> Result<&[f32]> {
        match self.source(name, shape)? {
            Source::F32(values) => Ok(values),
            _ => Err(format!("{name}: expected an f32 tensor").into()),
        }
    }
}

/// 파일에 있는 모양 그대로 읽는 텐서. [`Gguf::table`]과 [`Gguf::half_table`]로 만든다.
pub struct Table {
    map: Arc<Mmap>,
    kind: Kind,
    data: Range<usize>,
    cols: usize,
}

impl Table {
    /// 행 `row`를 f32로 읽는다.
    pub fn row(&self, row: usize, out: &mut [f32]) {
        // 만들 때 확인했으므로 언제나 있다.
        if let Some(source) = source(self.kind, &self.map[self.data.clone()]) {
            source.read(self.cols, row, out);
        }
    }

    /// [`Gguf::half_table`]로 만든 텐서의 값 전부.
    pub fn halves(&self) -> &[u16] {
        assert!(self.kind == Kind::F16, "not an f16 tensor");
        // SAFETY: 모든 비트 배열이 올바른 u16이다.
        unsafe { self.map[self.data.clone()].align_to::<u16>().1 }
    }
}

/// `kind` 형식의 텐서. f32인데 맞춰져 있지 않으면 없다.
fn source(kind: Kind, bytes: &[u8]) -> Option<Source<'_>> {
    Some(match kind {
        Kind::F32 => {
            // SAFETY: 모든 비트 배열이 올바른 f32다.
            let (head, values, tail) = unsafe { bytes.align_to::<f32>() };
            if !head.is_empty() || !tail.is_empty() {
                return None;
            }
            Source::F32(values)
        }
        Kind::F16 => Source::F16(bytes),
        Kind::Q4_0 => Source::Q4_0(bytes),
        Kind::Q8_0 => Source::Q8_0(bytes),
        Kind::Q4K => Source::Q4K(bytes),
        Kind::Q5K => Source::Q5K(bytes),
        Kind::Q6K => Source::Q6K(bytes),
    })
}

fn wrong(key: &str) -> Error {
    format!("unexpected type of metadata: {key}").into()
}

pub(crate) struct Reader<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) at: usize,
}

impl Reader<'_> {
    pub(crate) fn skip(&mut self, len: usize) -> Result<Range<usize>> {
        let end = self.at.checked_add(len).filter(|&end| end <= self.bytes.len()).ok_or("truncated GGUF file")?;
        let range = self.at..end;
        self.at = end;
        Ok(range)
    }

    pub(crate) fn take(&mut self, len: usize) -> Result<&[u8]> {
        let range = self.skip(len)?;
        Ok(&self.bytes[range])
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into()?)
    }

    pub(crate) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub(crate) fn size(&mut self) -> Result<usize> {
        Ok(usize::try_from(u64::from_le_bytes(self.array()?))?)
    }

    pub(crate) fn text(&mut self) -> Result<Range<usize>> {
        let len = self.size()?;
        self.skip(len)
    }

    fn value(&mut self, kind: u32) -> Result<Value> {
        Ok(match kind {
            0 => Value::U64(self.array::<1>()?[0].into()),
            1 => Value::I64(i8::from_le_bytes(self.array()?).into()),
            2 => Value::U64(u16::from_le_bytes(self.array()?).into()),
            3 => Value::I64(i16::from_le_bytes(self.array()?).into()),
            4 => Value::U64(self.u32()?.into()),
            5 => Value::I64(i32::from_le_bytes(self.array()?).into()),
            6 => Value::F64(f32::from_le_bytes(self.array()?).into()),
            7 => Value::Bool(self.array::<1>()?[0] != 0),
            8 => Value::Text(self.text()?),
            9 => {
                let (kind, len) = (self.u32()?, self.size()?);
                let start = self.at;
                let width = match kind {
                    0 | 1 | 7 => 1,
                    2 | 3 => 2,
                    4..=6 => 4,
                    10..=12 => 8,
                    8 => {
                        for _ in 0..len {
                            self.text()?;
                        }
                        0
                    }
                    _ => return Err("unsupported metadata array".into()),
                };
                self.skip(len.checked_mul(width).ok_or("metadata array too large")?)?;
                Value::Array { kind, len, data: start..self.at }
            }
            10 => Value::U64(u64::from_le_bytes(self.array()?)),
            11 => Value::I64(i64::from_le_bytes(self.array()?)),
            12 => Value::F64(f64::from_le_bytes(self.array()?)),
            _ => return Err(format!("unsupported metadata type {kind}").into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(out: &mut Vec<u8>, value: &str) {
        out.extend((value.len() as u64).to_le_bytes());
        out.extend(value.as_bytes());
    }

    fn file() -> Vec<u8> {
        let mut out = b"GGUF\x03\0\0\0".to_vec();
        out.extend(1u64.to_le_bytes());
        out.extend(2u64.to_le_bytes());
        text(&mut out, "size");
        out.extend([4, 0, 0, 0, 7, 0, 0, 0]);
        text(&mut out, "names");
        out.extend([9, 0, 0, 0, 8, 0, 0, 0]);
        out.extend(2u64.to_le_bytes());
        text(&mut out, "a");
        text(&mut out, "나");
        text(&mut out, "w");
        out.extend(1u32.to_le_bytes());
        out.extend(2u64.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(0u64.to_le_bytes());
        out.resize(out.len().next_multiple_of(ALIGNMENT), 0);
        out.extend(1.5f32.to_le_bytes());
        out.extend((-2.0f32).to_le_bytes());
        out
    }

    fn open(bytes: &[u8], name: &str) -> Result<Gguf> {
        let path = std::env::temp_dir().join(format!("verbatim-nn-{}-{name}.gguf", std::process::id()));
        std::fs::write(&path, bytes)?;
        let result = Gguf::open(&path);
        // Windows는 메모리에 연결된 파일을 지우지 못하므로 실패해도 둔다.
        let _ = std::fs::remove_file(&path);
        result
    }

    #[test]
    fn reads_metadata_and_tensors() {
        let gguf = open(&file(), "whole").unwrap();
        assert_eq!(gguf.size("size").unwrap(), 7);
        assert_eq!(gguf.texts("names").unwrap(), ["a", "나"]);
        assert_eq!(gguf.floats("w", &[2]).unwrap(), [1.5, -2.0]);
        assert!(gguf.floats("w", &[3]).is_err());
        assert!(gguf.text("size").is_err());
    }

    #[test]
    fn a_truncated_file_is_an_error() {
        let bytes = file();
        for len in 0..bytes.len() {
            assert!(open(&bytes[..len], "cut").is_err(), "{len}");
        }
    }

    /// 프로세스가 갖고 있는, 파일에서 되읽을 수 없는 메모리(MB).
    #[cfg(target_os = "linux")]
    fn private_memory() -> usize {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find_map(|line| line.strip_prefix("RssAnon:")).unwrap();
        line.split_whitespace().next().unwrap().parse::<usize>().unwrap() >> 10
    }

    /// 큰 모델의 행렬을 모두 다시 놓으면서 메모리와 시간을 잰다. 모델은 `MODEL`로 고른다.
    ///
    /// ```text
    /// MODEL=models/... cargo test -p verbatim-nn --release --lib weights_written -- --ignored --nocapture
    /// ```
    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "needs a model file"]
    fn weights_written_while_loading_do_not_pile_up_in_memory() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let model = std::env::var("MODEL").unwrap_or("models/cohere-transcribe-2.0-nano-Q8_0.gguf".to_owned());
        let (model, dir) = (root.join(model), root.join("target").join(format!("store-{}", std::process::id())));
        let mut pool = Pool::new(4);
        // 파일에 쓰면서 열기, 그 파일로 다시 열기, 메모리에 놓기.
        let mut peaks = Vec::new();
        let mut digests = Vec::new();
        for (name, while_loading, store) in [("written", true, true), ("saved", false, true), ("memory", false, false)]
        {
            let before = private_memory();
            let started = std::time::Instant::now();
            let mut gguf = Gguf::open(&model).unwrap();
            if store {
                gguf = gguf.with_store(&model, &dir);
            }
            if while_loading {
                gguf = gguf.save_while_loading();
            }
            let quantized = |tensor: &&(&String, &Tensor)| {
                !matches!(tensor.1.kind, Kind::F32 | Kind::F16) && tensor.1.shape.len() == 2
            };
            let mut names: Vec<_> = gguf.tensors.iter().collect();
            names.sort_by_key(|(name, _)| name.as_str());
            let mut peak = 0;
            let load = |pool: &mut Pool| {
                let matrices = names.iter().filter(quantized).map(|(name, tensor)| {
                    let matrix = gguf.matrix(pool, tensor.shape[0], &[(tensor.shape[1], (*name).clone())]);
                    peak = peak.max(private_memory());
                    matrix
                });
                matrices.collect::<Result<Vec<_>>>()
            };
            let matrices = gguf.part("decoder", &mut pool, load).unwrap();
            let opened = started.elapsed();
            let started = std::time::Instant::now();
            if let Some(unsaved) = gguf.unsaved() {
                unsaved.save().unwrap();
            }
            let bytes: usize = matrices.iter().map(|matrix| matrix.bytes().len()).sum();
            println!(
                "{name}: {} matrices, {} MB, opened in {opened:.0?}, saved in {:.0?}, private memory +{} MB",
                matrices.len(),
                bytes >> 20,
                started.elapsed(),
                peak - before
            );
            peaks.push(peak - before);
            let sum =
                |bytes: &[u8]| bytes.iter().fold(0u64, |sum, &byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
            digests.push(matrices.iter().map(|matrix| sum(matrix.bytes())).collect::<Vec<_>>());
        }
        std::fs::remove_dir_all(dir).unwrap();
        assert!(digests[0] == digests[2] && digests[1] == digests[2]);
        assert!(peaks[0] < peaks[2] / 2, "{peaks:?}");
    }
}
