//! 모델 파일 읽기. 파일을 메모리에 연결해 두고 필요한 부분만 읽는다.
//!
//! 받은 GGUF와, 그것으로 만든 파일 하나(`bundle.rs`)를 같은 방법으로 읽는다.

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use memmap2::{Mmap, MmapMut};

use crate::{
    Error, Result,
    bundle::{Bundle, Origin, Writer, is_bundle},
    kernels::{Matrix, Packing, Pool, Shared, Shortlist, Source, regrid, vec::f16_to_f32},
    prefix::Place,
    rough,
    store::{Store, Unsaved, bundle_stamp, stamp},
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
    pub(crate) fn from_id(id: u32) -> Option<Self> {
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

    pub(crate) fn id(self) -> u32 {
        match self {
            Self::F32 => 0,
            Self::F16 => 1,
            Self::Q4_0 => 2,
            Self::Q8_0 => 8,
            Self::Q4K => 12,
            Self::Q5K => 13,
            Self::Q6K => 14,
        }
    }

    /// 값 `count`개의 바이트 수. 블록에 나누어떨어지지 않으면 `None`.
    pub(crate) fn bytes(self, count: usize) -> Option<usize> {
        let (values, bytes) = self.block();
        count.is_multiple_of(values).then(|| (count / values).checked_mul(bytes))?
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
    /// 다시 놓은 행렬로만 남은 텐서는 비어 있다.
    data: Range<usize>,
}

pub struct Gguf {
    map: Arc<Mmap>,
    values: HashMap<String, Value>,
    tensors: HashMap<String, Tensor>,
    /// 다시 놓은 가중치를 두는 곳.
    store: Option<Arc<Store>>,
    /// GGUF가 아니라 만든 파일을 열었을 때 있다.
    bundle: Option<Bundle>,
    /// 여는 동안 만들고 있는 파일.
    making: Option<Making>,
    /// 읽어 둔 지시문의 상태를 두는 폴더와 모델을 알아보는 글. 없으면 `store`의 것을 쓴다.
    place: Option<(PathBuf, String)>,
    /// 점수를 먼저 어림하는 행렬이 없으면 만들지 여부.
    makes_rough: bool,
    /// 그 행렬을 연결한 파일.
    rough: Mutex<Option<Arc<Mmap>>>,
    /// 머리 부분이 있는 자리.
    head: Range<usize>,
    /// 파일이 아니라 메모리에서 복사했는지 여부. 버린 page를 다시 읽어 올 곳이 없다.
    copied: bool,
}

/// 여는 동안 읽은 것을 모아 파일 하나를 만드는 곳.
struct Making {
    /// 쓰다가 실패하면 없어진다. 그때는 나머지 행렬을 메모리에 놓는다.
    writer: Mutex<Option<Writer>>,
    /// 원본. 만드는 사이에 지워지면 만든 것도 남기지 않는다.
    gguf: PathBuf,
    /// 그대로 읽은 텐서의 이름과 4비트 눈금으로 옮길지 여부.
    read: Mutex<BTreeMap<String, bool>>,
    maps: Mutex<Vec<Arc<Mmap>>>,
}

/// 만들고 있는 파일에 아직 쓰지 않은 것.
pub(crate) struct Remains {
    map: Arc<Mmap>,
    head: Range<usize>,
    tensors: Vec<(String, Tensor, bool)>,
    writer: Writer,
    gguf: PathBuf,
}

impl Remains {
    pub(crate) fn bytes(&self) -> u64 {
        let size = |(_, tensor, grid): &(String, Tensor, bool)| {
            let count = tensor.shape.iter().product();
            if *grid { Kind::Q4_0.bytes(count).unwrap_or(0) } else { tensor.data.len() }
        };
        (self.head.len() + self.tensors.iter().map(size).sum::<usize>()) as u64
    }

    /// 나머지를 쓰고, 다시 읽어 확인한 뒤에 이름을 붙인다.
    pub(crate) fn save(self) -> Result<()> {
        /// 한 번에 옮기는 행의 수.
        const ROWS: usize = 1024;
        let Self { map, head, tensors, mut writer, gguf } = self;
        // 앱을 쓰는 동안 뒤에서 하는 일이라 CPU를 조금만 쓴다.
        let mut pool = Pool::new(2);
        writer.head(&map[head])?;
        for (name, Tensor { kind, shape, data }, grid) in tensors {
            let bytes = &map[data];
            if !grid {
                writer.plain(&name, kind, &shape, |write| write(bytes))?;
                continue;
            }
            let cols = shape[0];
            let rows: usize = shape[1..].iter().product();
            writer.plain(&name, Kind::Q4_0, &shape, |write| {
                for first in (0..rows).step_by(ROWS) {
                    let source = source(kind, bytes).ok_or_else(|| io::Error::other("misaligned tensor"))?;
                    write(&four_bits(source, cols, first..rows.min(first + ROWS), &mut pool))?;
                }
                Ok(())
            })?;
        }
        writer.finish(&mut pool, || gguf.exists())
    }
}

/// `rows`를 4비트 눈금으로 옮겨 Q4_0의 모양으로 놓는다. `cols`는 32의 배수다.
fn four_bits(source: Source, cols: usize, rows: Range<usize>, pool: &mut Pool) -> Vec<u8> {
    const BYTES: usize = 18;
    let row_bytes = cols / 32 * BYTES;
    let mut bytes = vec![0; rows.len() * row_bytes];
    let out = Shared::new(&mut bytes);
    pool.run(&|worker| {
        let mut values = vec![0.0; cols];
        for index in worker.chunks(rows.len(), 8).flatten() {
            source.read(cols, rows.start + index, &mut values);
            // SAFETY: 행마다 자기 자리에만 쓴다.
            let out = unsafe { out.get_mut(index * row_bytes..(index + 1) * row_bytes) };
            for (out, values) in out.as_chunks_mut::<BYTES>().0.iter_mut().zip(values.as_chunks().0) {
                let (scale, digits) = regrid(values);
                let (start, packed) = out.split_at_mut(2);
                start.copy_from_slice(&scale.to_le_bytes());
                for (i, packed) in packed.iter_mut().enumerate() {
                    *packed = digits[i].cast_unsigned() | digits[i + 16].cast_unsigned() << 4;
                }
            }
        }
    });
    bytes
}

/// 머리 부분에 적힌 것.
struct Head {
    values: HashMap<String, Value>,
    /// 이름, 형식, 모양, 텐서들이 시작하는 곳에서 잰 위치.
    tensors: Vec<(String, Kind, Vec<usize>, usize)>,
    end: usize,
}

fn read_head(bytes: &[u8], start: usize) -> Result<Head> {
    let mut reader = Reader { bytes, at: start };
    if reader.take(4)? != b"GGUF" || reader.u32()? != 3 {
        return Err("not a GGUF v3 file".into());
    }
    let (tensor_count, value_count) = (reader.size()?, reader.size()?);

    let mut values = HashMap::new();
    for _ in 0..value_count {
        let key = reader.text()?;
        let key = std::str::from_utf8(&bytes[key])?.to_owned();
        let kind = reader.u32()?;
        values.insert(key, reader.value(kind)?);
    }

    let mut tensors = Vec::new();
    for _ in 0..tensor_count {
        let name = reader.text()?;
        let name = std::str::from_utf8(&bytes[name])?.to_owned();
        let dimensions = reader.u32()?;
        let shape = (0..dimensions.min(4)).map(|_| reader.size()).collect::<Result<Vec<_>>>()?;
        let id = reader.u32()?;
        let kind = Kind::from_id(id).ok_or_else(|| format!("{name}: unsupported tensor type {id}"))?;
        tensors.push((name, kind, shape, reader.size()?));
    }
    Ok(Head { values, tensors, end: reader.at })
}

impl Gguf {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        // SAFETY: 앱은 받은 모델 파일을 고치지 않는다.
        let map = Arc::new(unsafe { Mmap::map(&file)? });
        if is_bundle(&map) { Self::open_bundle(map) } else { Self::read(map) }
    }

    /// 앱에 넣은 파일처럼 이미 메모리에 있는 것을 복사해 연다.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut map = MmapMut::map_anon(bytes.len())?;
        map.copy_from_slice(bytes);
        Ok(Self { copied: true, ..Self::read(Arc::new(map.make_read_only()?))? })
    }

    fn read(map: Arc<Mmap>) -> Result<Self> {
        let Head { values, tensors: infos, end } = read_head(&map, 0)?;
        let alignment = match values.get("general.alignment") {
            Some(Value::U64(value)) => usize::try_from(*value)?.max(1),
            _ => ALIGNMENT,
        };
        let base = end.next_multiple_of(alignment);
        let mut tensors = HashMap::new();
        for (name, kind, shape, offset) in infos {
            let count =
                shape.iter().try_fold(1usize, |count, &size| count.checked_mul(size)).ok_or("tensor too large")?;
            let start = base.checked_add(offset).ok_or("tensor offset too large")?;
            let end = kind.bytes(count).and_then(|size| start.checked_add(size)).filter(|&end| end <= map.len());
            let end = end.ok_or_else(|| format!("{name}: the tensor does not fit in the file"))?;
            tensors.insert(name, Tensor { kind, shape, data: start..end });
        }
        Ok(Self {
            map,
            values,
            tensors,
            store: None,
            bundle: None,
            making: None,
            place: None,
            makes_rough: true,
            rough: Mutex::default(),
            head: 0..end,
            copied: false,
        })
    }

    fn open_bundle(map: Arc<Mmap>) -> Result<Self> {
        let bundle = Bundle::open(map.clone())?;
        let head = bundle.head()?;
        let Head { values, tensors, .. } = read_head(&map[..head.end], head.start)?;
        // 다시 놓은 행렬로 남은 것도 모양은 알 수 있다.
        let shapes = tensors.into_iter().map(|(name, kind, shape, _)| (name, Tensor { kind, shape, data: 0..0 }));
        let mut tensors: HashMap<_, _> = shapes.collect();
        tensors.extend(bundle.plain().map(|plain| {
            (plain.name.to_owned(), Tensor { kind: plain.kind, shape: plain.shape.to_vec(), data: plain.data })
        }));
        Ok(Self {
            map,
            values,
            tensors,
            store: None,
            bundle: Some(bundle),
            making: None,
            place: None,
            makes_rough: true,
            rough: Mutex::default(),
            head,
            copied: false,
        })
    }

    /// 머리 부분의 크기.
    #[cfg(test)]
    pub(crate) fn head_bytes(&self) -> usize {
        self.head.len()
    }

    /// 만든 파일이면 내용이 깨지지 않았는지 확인한다. 토큰마다 한 줄씩 읽는 큰 텐서는 보지 않는다.
    pub fn check(&self, pool: &mut Pool) -> Result<()> {
        self.bundle.as_ref().map_or(Ok(()), |bundle| bundle.check(pool, false))
    }

    /// GGUF가 아니라 그것으로 만든 파일인지 여부.
    pub fn is_bundle(&self) -> bool {
        self.bundle.is_some()
    }

    /// 만든 파일에 들어 있는 것의 이름, 형식, 모양. GGUF이면 비어 있다.
    pub fn contents(&self) -> Vec<String> {
        self.bundle.as_ref().map(Bundle::contents).unwrap_or_default()
    }

    /// 여는 동안 읽은 것으로 파일 하나를 만든다. `path`는 이 GGUF, `to`는 만들 파일의 자리, `origin`은 이
    /// GGUF의 SHA-256이다.
    ///
    /// 연 뒤에 [`unsaved`](Self::unsaved)를 저장해야 완성된다. 만들지 못하면 메모리에 놓고 연다.
    ///
    /// 여기서는 `origin`이 맞는지 보지 않는다. 상한 GGUF로 만들면 틀린 값이 그대로 들어가고 다시 알아낼 수 없으므로, 부르는 쪽이
    /// 저장하기 전에 확인해야 한다.
    pub fn make_bundle(mut self, path: &Path, to: &Path, origin: Origin) -> Self {
        if self.bundle.is_none()
            && let Ok(writer) = Writer::create(to, origin)
        {
            let writer = Mutex::new(Some(writer));
            self.making =
                Some(Making { writer, gguf: path.to_owned(), read: Mutex::default(), maps: Mutex::default() });
        }
        self
    }

    /// 읽어 둔 지시문의 상태를 `dir`에 둔다. `path`는 이 모델의 파일이다. 받은 GGUF의 SHA-256인
    /// `origin`을 주면, 그것으로 만든 파일로 열었을 때와 같은 상태를 쓴다.
    pub fn keep_prefixes(mut self, path: &Path, origin: Option<Origin>, dir: &Path) -> Self {
        let origin = self.bundle.as_ref().map(Bundle::origin).or(origin);
        let stamp = origin.map_or_else(|| stamp(path), |origin| Ok(bundle_stamp(&origin)));
        self.place = stamp.ok().map(|stamp| (dir.to_owned(), stamp));
        self
    }

    /// 점수를 먼저 어림하는 행렬을 저장해 둔 것이 없으면, `makes`일 때만 만들어 저장한다. 저장 공간이 모자랄 때 끈다.
    pub fn make_rough(mut self, makes: bool) -> Self {
        self.makes_rough = makes;
        self
    }

    /// `exact`에서 값이 가장 큰 출력을 빨리 찾게 하는 것. 읽어 둔 지시문의 상태를 두는 폴더에 저장하고, 그런 폴더가 없으면 메모리에 둔다.
    pub(crate) fn shortlist(&self, pool: &mut Pool, exact: &Matrix) -> Option<Shortlist> {
        let Some(place) = self.place() else { return self.makes_rough.then(|| Shortlist::new(pool, exact)) };
        let (map, list) = rough::open(place, pool, exact, self.makes_rough)?;
        release(&map);
        *self.rough.lock().unwrap() = Some(map);
        Some(list)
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
        let own = self.place.as_ref().map(|(dir, stamp)| Place { dir, stamp });
        own.or_else(|| self.store.as_ref().map(|store| store.place()))
    }

    /// 파일에 없어서 메모리에 놓은 가중치. 한 번만 돌려준다.
    pub fn unsaved(&self) -> Option<Unsaved> {
        if let Some(making) = &self.making {
            let writer = making.writer.lock().unwrap().take()?;
            let read = std::mem::take(&mut *making.read.lock().unwrap());
            let tensors = read.into_iter().map(|(name, grid)| {
                let tensor = self.tensors[&name].clone();
                (name, tensor, grid)
            });
            let (map, head, gguf) = (self.map.clone(), self.head.clone(), making.gguf.clone());
            return Some(Remains { map, head, tensors: tensors.collect(), writer, gguf }.into());
        }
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
        if self.bundle.is_some() {
            release(&self.map);
        }
        if let Some(making) = &self.making {
            making.maps.lock().unwrap().iter().for_each(|map| release(map));
        }
        if let Some(map) = &*self.rough.lock().unwrap() {
            release(map);
        }
    }

    /// 읽은 부분을 프로세스의 메모리에서 뺀다. 다시 읽으면 운영체제가 파일에서 가져온다.
    ///
    /// 가중치를 다시 놓은 뒤에는 원본이 필요 없는데, 그대로 두면 앱이 쓰는 메모리로 잡힌다.
    pub fn release(&self) {
        // 만든 파일에는 원본이 없다.
        if self.bundle.is_none() && !self.copied {
            release(&self.map);
        }
    }

    /// 파일을 만들고 있으면, 그대로 읽은 텐서를 적어 둔다.
    fn note(&self, name: &str, grid: bool) {
        if let Some(making) = &self.making {
            making.read.lock().unwrap().insert(name.to_owned(), grid);
        }
    }

    fn value(&self, key: &str) -> Result<&Value> {
        self.values.get(key).ok_or_else(|| format!("missing metadata: {key}").into())
    }

    /// 가중치를 모두 읽기 전에 부르면 파일을 디스크에서 한꺼번에 읽어 온다. Windows는 page를 만질 때마다 조금씩 읽어, 부르지 않으면 큰
    /// 모델을 여는 데 몇 배 오래 걸린다. 다 읽은 뒤에는 [`give_back`](Self::give_back)을 부른다.
    ///
    /// 남은 메모리가 파일보다 적으면 읽어 둔 것이 쓰기 전에 밀려나므로 아무 일도 하지 않는다.
    #[cfg(windows)]
    pub fn read_ahead(&self, pool: &mut Pool) {
        if fits(self.map.len(), free_memory()) {
            read_ahead(&self.map, pool);
        }
    }

    /// 파일에서 읽은 부분을 프로세스의 메모리에서 뺀다. 2 GB에 0.4초쯤 걸리므로 배경에서 하고 기다리지 않는다.
    #[cfg(windows)]
    pub fn give_back(&self) {
        let map = self.map.clone();
        let work = move || {
            // 잠그지 않은 page에 부르면 프로세스의 메모리에서 빼고, 잠그지 않았다는 오류를 돌려준다.
            // SAFETY: 범위는 연결해 둔 파일이고 버린 page는 다음에 읽을 때 돌아온다.
            _ = unsafe { windows::Win32::System::Memory::VirtualUnlock(map.as_ptr().cast(), map.len()) };
        };
        // 스레드를 만들지 못하면 메모리를 늦게 돌려줄 뿐이다.
        _ = std::thread::Builder::new().name("give-back".to_owned()).spawn(work);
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
        if tensor.data.is_empty() && !shape.contains(&0) {
            return Err(self
                .bundle
                .as_ref()
                .map_or_else(|| format!("{name}: the tensor is empty").into(), |b| b.lack().into()));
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
        self.note(name, false);
        Ok(Table { map: self.map.clone(), kind: *kind, data: data.clone(), cols, grid: false })
    }

    /// [`table`](Self::table)과 같고, 값을 원래의 4비트 눈금으로 옮겨 읽는다. 처음부터 4비트로 쓸 것을 정해 두고 학습한 텐서에만
    /// 쓴다. 파일 하나로 만들 때는 옮긴 값을 4비트로 저장한다.
    pub fn grid_table(&self, name: &str, shape: &[usize]) -> Result<Table> {
        let table = self.table(name, shape)?;
        if !table.cols.is_multiple_of(32) {
            return Err(format!("{name}: a row does not end at a block").into());
        }
        let grid = table.kind != Kind::Q4_0;
        self.note(name, grid);
        Ok(Table { grid, ..table })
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
        self.stack(pool, cols, parts, Packing::of)
    }

    /// [`matrix`](Self::matrix)와 같고, 값을 원래의 4비트 눈금으로 옮겨 놓는다. [`grid_table`](Self::grid_table)처럼 4비트로 쓸 것을
    /// 정해 두고 학습한 텐서에만 쓴다.
    pub fn grid_matrix(&self, pool: &mut Pool, cols: usize, parts: &[(usize, String)]) -> Result<Matrix> {
        self.stack(pool, cols, parts, |_| Packing::S4)
    }

    fn stack(
        &self,
        pool: &mut Pool,
        cols: usize,
        parts: &[(usize, String)],
        packing: impl FnOnce(&[(usize, Source)]) -> Packing,
    ) -> Result<Matrix> {
        let name = parts.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(" ");
        if let Some(bundle) = &self.bundle {
            return bundle.matrix(&name, parts.iter().map(|(rows, _)| rows).sum(), cols);
        }
        let sources = parts.iter().map(|(rows, name)| Ok((*rows, self.source(name, &[cols, *rows])?)));
        let sources = sources.collect::<Result<Vec<_>>>()?;
        self.pack_as(packing(&sources), pool, name, cols, &sources)
    }

    /// 텐서를 그대로 쓰지 않는 행렬. `name`은 저장한 파일에서 찾을 이름이고 모델 안에서 하나뿐이어야 한다.
    pub fn pack(&self, pool: &mut Pool, name: String, cols: usize, sources: &[(usize, Source)]) -> Result<Matrix> {
        self.pack_as(Packing::of(sources), pool, name, cols, sources)
    }

    fn pack_as(
        &self,
        packing: Packing,
        pool: &mut Pool,
        name: String,
        cols: usize,
        sources: &[(usize, Source)],
    ) -> Result<Matrix> {
        let rows = sources.iter().map(|(rows, _)| rows).sum();
        if let Some(matrix) = self.store.as_ref().and_then(|store| store.find(&name, packing, rows, cols)) {
            return Ok(matrix);
        }
        let matrix = Matrix::pack_as(packing, pool, cols, sources)?;
        if let Some(making) = &self.making {
            return Ok(self.write(making, &name, matrix));
        }
        let Some(store) = &self.store else { return Ok(matrix) };
        let matrix = store.add(name, matrix);
        if store.is_writing() {
            // 원본도 다 읽은 만큼 메모리에 쌓이지 않게 한다.
            self.release();
        }
        Ok(matrix)
    }

    /// 만들고 있는 파일에 행렬을 쓰고, 메모리 대신 그 파일을 읽는 행렬을 돌려준다. 저장 공간이 모자라 쓰지 못하면 그대로 돌려준다.
    fn write(&self, making: &Making, name: &str, matrix: Matrix) -> Matrix {
        let mut writer = making.writer.lock().unwrap();
        match writer.as_mut().map(|writer| writer.matrix(name, &matrix)) {
            Some(Ok((map, mapped))) => {
                making.maps.lock().unwrap().push(map);
                // 원본도 다 읽은 만큼 메모리에 쌓이지 않게 한다.
                self.release();
                mapped
            }
            Some(Err(_)) => {
                *writer = None;
                matrix
            }
            None => matrix,
        }
    }

    /// 모양이 `shape`인 f32 텐서.
    pub fn floats(&self, name: &str, shape: &[usize]) -> Result<&[f32]> {
        match self.source(name, shape)? {
            Source::F32(values) => {
                self.note(name, false);
                Ok(values)
            }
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
    /// 읽은 값을 4비트 눈금으로 옮길지 여부.
    grid: bool,
}

impl Table {
    /// 행 `row`를 f32로 읽는다.
    pub fn row(&self, row: usize, out: &mut [f32]) {
        // 만들 때 확인했으므로 언제나 있다.
        if let Some(source) = source(self.kind, &self.map[self.data.clone()]) {
            source.read(self.cols, row, out);
        }
        if self.grid {
            for values in out[..self.cols].as_chunks_mut().0 {
                let (scale, digits) = regrid(values);
                *values = digits.map(|digit| f16_to_f32(scale) * (f32::from(digit) - 8.0));
            }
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

/// 다른 프로그램을 밀어내지 않고 쓸 수 있는 물리 메모리. 알 수 없으면 0이다.
#[cfg(windows)]
fn free_memory() -> u64 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: 구조체의 크기를 적어 넘긴다.
    match unsafe { GlobalMemoryStatusEx(&mut status) } {
        Ok(()) => status.ullAvailPhys,
        Err(_) => 0,
    }
}

/// 크기가 `len`인 파일을 모두 읽어 두어도 되는지 본다.
#[cfg(windows)]
fn fits(len: usize, free: u64) -> bool {
    free > len as u64
}

/// 파일 전체를 프로세스의 메모리에 올려 둔다.
#[cfg(windows)]
fn read_ahead(map: &Mmap, pool: &mut Pool) {
    use windows::Win32::System::{
        Memory::{PrefetchVirtualMemory, WIN32_MEMORY_RANGE_ENTRY},
        Threading::GetCurrentProcess,
    };
    const PAGE: usize = 4096;
    let all = WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: map.as_ptr().cast_mut().cast(), NumberOfBytes: map.len() };
    // 먼저 디스크에서 한꺼번에 읽게 한다. 실패해도 아래에서 읽으므로 느려질 뿐이다.
    // SAFETY: 범위는 연결해 둔 파일이다.
    _ = unsafe { PrefetchVirtualMemory(GetCurrentProcess(), &[all], 0) };
    // 읽어 둔 page를 차례로 만져 프로세스의 메모리에 잇는다.
    pool.run(&|worker| {
        for pages in worker.chunks(map.len().div_ceil(PAGE), 256) {
            std::hint::black_box(pages.fold(0, |all, page| all ^ map[page * PAGE]));
        }
    });
}

/// 파일에서 읽은 부분을 프로세스의 메모리에서 뺀다.
pub(crate) fn release(map: &Mmap) {
    // SAFETY: 파일을 읽기 전용으로 연결했으므로 버린 page는 다음에 읽을 때 같은 내용으로 돌아온다.
    #[cfg(unix)]
    let _ = unsafe { map.unchecked_advise(memmap2::UncheckedAdvice::DontNeed) };
    // Windows에서는 page의 수만큼 걸려 자주 부를 수 없다. `Gguf::give_back`을 따로 부른다.
    #[cfg(not(unix))]
    let _ = map;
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

    #[cfg(windows)]
    #[test]
    fn a_file_larger_than_the_free_memory_is_not_read_ahead() {
        assert!(fits(2 << 30, 3 << 30));
        assert!(!fits(3 << 30, 2 << 30));
        // 얼마나 남았는지 모르면 읽지 않는다.
        assert!(!fits(1, 0));
        assert!(free_memory() > 0);
    }

    /// 미리 읽거나 메모리에서 빼도 내용은 그대로다.
    #[cfg(windows)]
    #[test]
    fn reading_ahead_and_giving_back_keep_the_contents() {
        let gguf = open(&file(), "ahead").unwrap();
        let before = gguf.map.to_vec();
        gguf.read_ahead(&mut Pool::new(2));
        gguf.give_back();
        assert_eq!(before, gguf.map[..]);
    }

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
        let gguf = Gguf::from_bytes(&file()).unwrap();
        gguf.release();
        assert_eq!(gguf.floats("w", &[2]).unwrap(), [1.5, -2.0]);
        assert!(Gguf::from_bytes(&[]).is_err());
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
