//! 커널이 읽는 순서로 다시 놓은 가중치를 파일에 두고 mmap으로 읽는다.
//!
//! 파일에서 읽은 메모리는 시스템이 모자랄 때 비우고 다시 읽을 수 있고, 모델을 다시 열 때 가중치를 또 놓지 않아도 된다.
//!
//! 모델은 필요한 때가 다른 부분(decoder, encoder)마다 파일 하나를 쓴다. 정수는 모두 little endian이다.
//!
//! ```text
//!   0..8   "VERBPCK2"
//!   8..16  64바이트 뒤의 모든 내용에서 구한 값
//!  16..24  표의 위치(u64)
//!  64..    64바이트로 정렬한 행렬들. 배치는 `kernels/packed.rs`에 있다
//!  표      표식의 길이(u64)와 글, 행렬의 수(u64)
//!          행렬마다 이름의 길이(u64)와 이름, 형식(u32), rows, cols, 파일에서의 위치(u64)
//! ```
//!
//! 표가 끝에 있어서 행렬을 만드는 대로 쓸 수 있다. 큰 모델은 이렇게 저장하면서 열어, 가중치 전체가 한꺼번에 메모리에 놓이지 않게
//! 한다.
//!
//! 표식에는 원본 파일의 이름, 크기, 고친 시각과 배치의 판이 있다. 하나라도 다르거나 내용에서 구한 값이 다르면 파일을 버린다.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::UNIX_EPOCH,
};

use memmap2::{Mmap, MmapOptions};

use crate::{
    Result,
    bundle::{self, Origin},
    gguf::{Reader, Remains, release},
    kernels::{LAYOUT, Matrix, Packing, Pool, Shared},
    prefix::{self, Place},
    rough,
};

const MAGIC: &[u8; 8] = b"VERBPCK2";
/// 표의 위치가 있는 자리.
const TABLE: usize = 16;
/// 내용에서 구한 값이 덮는 범위의 시작.
const COVERED: usize = ALIGN;
const ALIGN: usize = 64;
/// 내용에서 값을 구하는 단위. 여러 스레드가 나누어 계산한다.
pub(crate) const PART: usize = 1 << 20;

/// 모델 하나의 다시 놓은 가중치를 두는 폴더.
pub(crate) struct Store {
    model: PathBuf,
    dir: PathBuf,
    stamp: String,
    /// 여는 동안 저장할지 여부. 아니면 연 뒤에 저장한다.
    while_loading: bool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    loading: Option<Loading>,
    /// 확인을 마친 파일.
    files: HashMap<&'static str, Arc<Packed>>,
    /// 여는 동안 저장한 행렬. 파일의 일부씩 따로 연결했다.
    maps: Vec<Arc<Mmap>>,
    /// 파일에 없어서 메모리에 놓은 부분.
    unsaved: Vec<Loading>,
    /// 파일로 저장했지만 모델은 아직 메모리에 있는 것을 쓰는 부분.
    saved: Vec<&'static str>,
}

/// 여는 중인 부분.
struct Loading {
    part: &'static str,
    file: Option<Arc<Packed>>,
    weights: Vec<(String, Matrix)>,
    /// 파일에 없는 행렬이 있었는지 여부.
    changed: bool,
    /// 여는 동안 쓰고 있는 파일.
    out: Option<Writer>,
    /// 쓰다가 실패해 앞의 행렬이 `weights`에 없는지 여부. 이번에는 저장하지 않는다.
    broken: bool,
}

/// 아직 파일에 없는 가중치. 모델을 쓰는 동안 다른 스레드에서 저장할 수 있다. 저장하지 않고 버리면 여는 동안 쓴 파일도 지워진다.
pub struct Unsaved(Rest);

enum Rest {
    Parts(Parts),
    Bundle(Remains),
}

struct Parts {
    store: Arc<Store>,
    parts: Vec<Loading>,
}

impl Loading {
    fn new(part: &'static str, file: Option<Arc<Packed>>) -> Self {
        Self { part, file, weights: Vec::new(), changed: false, out: None, broken: false }
    }
}

impl Store {
    pub(crate) fn open(model: &Path, dir: &Path) -> io::Result<Self> {
        let stamp = stamp(model)?;
        Ok(Self { model: model.to_owned(), dir: dir.to_owned(), stamp, while_loading: false, state: Mutex::default() })
    }

    /// 읽어 둔 지시문의 상태를 두는 곳.
    pub(crate) fn place(&self) -> Place<'_> {
        Place { dir: &self.dir, stamp: &self.stamp }
    }

    pub(crate) fn save_while_loading(&mut self) {
        self.while_loading = true;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub(crate) fn begin(&self, part: &'static str, pool: &mut Pool) {
        let known = self.state().files.get(part).cloned();
        let file = known.or_else(|| {
            let path = path(&self.dir, part);
            let opened = Packed::open(&path, &self.stamp, pool);
            if opened.is_err() {
                // 쓸 수 없는 파일이 저장 공간을 차지하지 않게 한다.
                let _ = fs::remove_file(&path);
            }
            opened.ok().map(Arc::new)
        });
        let mut loading = Loading::new(part, file);
        if self.while_loading && loading.file.is_none() {
            // 만들지 못하면 메모리에 놓는다.
            loading.out = fs::create_dir_all(&self.dir).and_then(|()| Writer::create(new_path(&self.dir, part))).ok();
        }
        self.state().loading = Some(loading);
    }

    pub(crate) fn end(&self, loaded: bool) {
        let mut state = self.state();
        let Some(loading) = state.loading.take() else { return };
        if !loaded {
            return;
        }
        state.unsaved.retain(|other| other.part != loading.part);
        if loading.changed {
            state.files.remove(loading.part);
            if !loading.broken {
                state.unsaved.push(loading);
            }
        } else if let Some(file) = loading.file {
            state.files.insert(loading.part, file);
        }
    }

    /// 파일에 있는 행렬. 모양이나 형식이 다르면 없는 것으로 본다.
    pub(crate) fn find(&self, name: &str, packing: Packing, rows: usize, cols: usize) -> Option<Matrix> {
        let mut state = self.state();
        let loading = state.loading.as_mut()?;
        let matrix = loading.file.as_ref()?.matrix(name, packing, rows, cols)?;
        loading.weights.push((name.to_owned(), matrix.clone()));
        Some(matrix)
    }

    /// 메모리에 새로 놓은 행렬을 기억한다. 여는 동안 저장하는 중이면 파일에 쓰고, 메모리 대신 그 파일을 읽는 행렬을 돌려준다.
    pub(crate) fn add(&self, name: String, matrix: Matrix) -> Matrix {
        let mut state = self.state();
        let State { loading: Some(loading), maps, .. } = &mut *state else { return matrix };
        loading.changed = true;
        if let Some(out) = &mut loading.out {
            match out.put(name.clone(), &matrix).and_then(|start| out.map(&matrix, start)) {
                Ok((map, matrix)) => {
                    maps.push(map);
                    return matrix;
                }
                // 저장 공간이 모자라는 때다. 앞서 쓴 행렬은 파일을 지워도 닫을 때까지 읽을 수 있고, 나머지는 메모리에 놓는다.
                Err(_) => {
                    loading.out = None;
                    loading.broken = true;
                }
            }
        }
        loading.weights.push((name, matrix.clone()));
        matrix
    }

    /// 여는 동안 저장하고 있는지 여부.
    pub(crate) fn is_writing(&self) -> bool {
        self.state().loading.as_ref().is_some_and(|loading| loading.out.is_some())
    }

    pub(crate) fn unsaved(self: &Arc<Self>) -> Option<Unsaved> {
        let parts = std::mem::take(&mut self.state().unsaved);
        (!parts.is_empty()).then(|| Unsaved(Rest::Parts(Parts { store: self.clone(), parts })))
    }

    pub(crate) fn take_saved(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.state().saved)
    }

    /// 파일에서 읽은 부분을 프로세스의 메모리에서 뺀다.
    pub(crate) fn release(&self) {
        let state = self.state();
        state.files.values().for_each(|file| release(&file.map));
        state.maps.iter().for_each(|map| release(map));
    }
}

/// 모델을 나눈 부분. 필요한 때가 서로 달라서 파일도 따로 둔다. 모델마다 이 가운데 있는 것만 쓴다.
pub(crate) const DECODER: &str = "decoder";
pub(crate) const ENCODER: &str = "encoder";
/// 단어 경계 head.
pub(crate) const BOUNDARY: &str = "boundary";
const PARTS: [&str; 3] = [DECODER, ENCODER, BOUNDARY];

/// 모델을 여는 데 필요한 가중치가 `dir`에 모두 있는지 여부. 있으면 원본 파일은 거의 읽지 않는다. `external`은 encoder를 이
/// crate 밖에서 실행하는지 여부다. 앞부분만 읽으므로 내용이 깨진 것은 알지 못한다.
pub fn is_saved(model: &Path, dir: &Path, external: bool) -> bool {
    let parts: &[&str] = if external { &[DECODER] } else { &[DECODER, ENCODER] };
    stamp(model).is_ok_and(|stamp| parts.iter().all(|part| is_current(&path(dir, part), &stamp)))
}

/// `dir`에서 쓸 수 없는 파일을 지운다: 모델이나 배치가 바뀌기 전의 것, 쓰다 만 것, 더는 저장하지 않는 부분.
///
/// 모델을 열기 전에, 저장하는 스레드가 없을 때 불러야 한다. 다시 열지 않는 모델의 옛 파일은 여기서만 지워진다.
pub fn clean(model: &Path, dir: &Path) {
    clean_others(stamp(model).ok(), dir);
}

/// 언어 모델의 [`clean`]. 파일을 바꾸기 전과 뒤에 같은 지시문의 상태를 쓰므로 받은 GGUF의 SHA-256으로 가린다.
pub fn clean_prefixes(origin: &Origin, dir: &Path) {
    clean_others(Some(bundle_stamp(origin)), dir);
}

fn clean_others(stamp: Option<String>, dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let file = entry.path();
        let known = PARTS.iter().any(|part| file == path(dir, part));
        let usable = |stamp: &String| {
            (known && is_current(&file, stamp)) || prefix::is_current(&file, stamp) || rough::is_current(&file, stamp)
        };
        if !stamp.as_ref().is_some_and(usable) {
            let _ = fs::remove_file(file);
        }
    }
    // 비어 있을 때만 지워진다.
    let _ = fs::remove_dir(dir);
}

fn is_current(path: &Path, stamp: &str) -> bool {
    let read = || {
        let file = File::open(path)?;
        // SAFETY: 이 파일은 고치지 않고 새 파일로 바꾼다.
        let map = unsafe { Mmap::map(&file)? };
        read_table(&map, stamp)
    };
    read().is_ok()
}

/// 이 모델에서 만든 파일인지 확인하는 글.
pub(crate) fn stamp(model: &Path) -> io::Result<String> {
    if let Some(origin) = bundle::origin(model) {
        return Ok(bundle_stamp(&origin));
    }
    let data = fs::metadata(model)?;
    let modified = data.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let name = model.file_name().unwrap_or_default().to_string_lossy();
    Ok(format!("{LAYOUT}\n{name}\n{} bytes\nmodified {modified}", data.len()))
}

/// 파일 하나로 만든 모델을 알아보는 글. 만드는 동안 GGUF로 연 것과 만든 뒤에 연 것이 같다.
pub(crate) fn bundle_stamp(origin: &Origin) -> String {
    let origin: String = origin.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{LAYOUT}\nsha256 {origin}")
}

fn path(dir: &Path, part: &str) -> PathBuf {
    dir.join(format!("{part}.bin"))
}

/// 다 쓰기 전의 파일.
fn new_path(dir: &Path, part: &str) -> PathBuf {
    dir.join(format!("{part}.new"))
}

impl From<Remains> for Unsaved {
    fn from(remains: Remains) -> Self {
        Self(Rest::Bundle(remains))
    }
}

impl Unsaved {
    /// 앞으로 더 쓸 저장 공간. 표의 크기와 여는 동안 이미 쓴 것은 넣지 않는다.
    pub fn bytes(&self) -> u64 {
        match &self.0 {
            Rest::Parts(parts) => parts.bytes(),
            Rest::Bundle(remains) => remains.bytes(),
        }
    }

    /// 파일로 저장한다. 실패하면 만들던 파일을 지우고, 모델은 지금 있는 가중치를 계속 쓴다.
    ///
    /// 부분마다 저장한 것은 그 뒤에 모델의 `reopen`을 불러야 파일을 쓴다. 파일 하나로 만든 것은 모델이 이미 그 파일을 읽고 있다.
    pub fn save(self) -> Result<()> {
        match self.0 {
            Rest::Parts(parts) => parts.save(),
            Rest::Bundle(remains) => remains.save(),
        }
    }
}

impl Parts {
    fn bytes(&self) -> u64 {
        self.parts.iter().flat_map(|part| &part.weights).map(|(_, matrix)| matrix.bytes().len() as u64).sum()
    }

    fn save(self) -> Result<()> {
        // 같은 모델을 두 곳에서 열었을 때 같은 이름의 파일을 함께 쓰지 않게 한다.
        static WRITING: Mutex<()> = Mutex::new(());
        let _writing = WRITING.lock().unwrap();
        let Self { store, parts } = self;
        let mut pool = Pool::new(1);
        fs::create_dir_all(&store.dir)?;
        for Loading { part, weights, file, out, .. } in parts {
            let (to, new) = (path(&store.dir, part), new_path(&store.dir, part));
            let written_early = out.is_some();
            let write = || {
                let mut out = match out {
                    Some(out) => out,
                    None => Writer::create(new.clone())?,
                };
                for (name, matrix) in &weights {
                    out.put(name.clone(), matrix)?;
                }
                out.finish(&store.stamp)?;
                // 저장하는 사이에 모델을 지웠거나 새로 받았으면 남기지 않는다.
                if stamp(&store.model)? != store.stamp {
                    return Err(io::Error::other("the model changed"));
                }
                fs::rename(&new, &to)
            };
            if let Err(e) = write() {
                let _ = fs::remove_file(&new);
                // 비어 있을 때만 지워진다.
                let _ = fs::remove_dir(&store.dir);
                return Err(e.into());
            }
            if written_early {
                // 모델이 이미 이 파일을 읽고 있다.
                continue;
            }
            drop((weights, file));
            let packed = Packed::open(&to, &store.stamp, &mut pool)?;
            release(&packed.map);
            let mut state = store.state();
            state.files.insert(part, Arc::new(packed));
            state.saved.push(part);
        }
        Ok(())
    }
}

/// 가중치 파일 하나.
struct Packed {
    map: Arc<Mmap>,
    entries: HashMap<String, Entry>,
}

#[derive(Clone, Copy)]
struct Entry {
    packing: Packing,
    rows: usize,
    cols: usize,
    start: usize,
}

/// 표를 읽고 파일의 길이가 맞는지 확인한다.
fn read_table(bytes: &[u8], stamp: &str) -> Result<HashMap<String, Entry>> {
    if bytes.len() < COVERED || bytes[..MAGIC.len()] != *MAGIC {
        return Err("not a packed weight file".into());
    }
    let table = Reader { bytes, at: TABLE }.size()?;
    let mut reader = Reader { bytes, at: table };
    let found = reader.text()?;
    if &bytes[found] != stamp.as_bytes() {
        return Err("the packed weights are for another model or layout".into());
    }
    let count = reader.size()?;
    let mut entries = HashMap::new();
    for _ in 0..count {
        let name = reader.text()?;
        let name = std::str::from_utf8(&bytes[name])?.to_owned();
        let packing = Packing::from_id(reader.u32()?).ok_or("unknown packing")?;
        let (rows, cols, start) = (reader.size()?, reader.size()?, reader.size()?);
        let known = rows.checked_mul(cols).is_some_and(|count| count / 2 <= bytes.len()) && start.is_multiple_of(ALIGN);
        let end = known.then(|| packing.size(rows, cols)).and_then(|size| start.checked_add(size));
        if start < COVERED || end.is_none_or(|end| end > table) {
            return Err("a packed weight is out of the file".into());
        }
        entries.insert(name, Entry { packing, rows, cols, start });
    }
    if reader.at != bytes.len() {
        return Err("the packed weight file is cut".into());
    }
    Ok(entries)
}

impl Packed {
    fn open(path: &Path, stamp: &str, pool: &mut Pool) -> Result<Self> {
        let file = File::open(path)?;
        // SAFETY: 이 파일은 고치지 않고 새 파일로 바꾼다. 바꾸거나 지워도 연결한 내용은 남는다.
        let map = unsafe { Mmap::map(&file)? };
        let entries = read_table(&map, stamp)?;
        if map[MAGIC.len()..TABLE] != join(digest(&map[COVERED..], pool), word(&map[TABLE..])).to_le_bytes() {
            return Err("the packed weight file is damaged".into());
        }
        Ok(Self { map: Arc::new(map), entries })
    }

    fn matrix(&self, name: &str, packing: Packing, rows: usize, cols: usize) -> Option<Matrix> {
        let entry = self.entries.get(name).filter(|e| (e.packing, e.rows, e.cols) == (packing, rows, cols))?;
        Matrix::from_bytes(packing, rows, cols, self.map.clone(), entry.start).ok()
    }
}

/// 행렬을 차례로 쓰고 내용의 값을 함께 구한다. [`finish`](Self::finish)로 마치지 않고 버리면 쓰던 파일을 지운다.
struct Writer {
    path: PathBuf,
    file: File,
    entries: Vec<(String, Entry)>,
    at: usize,
    digester: Digester,
    finished: bool,
}

impl Drop for Writer {
    fn drop(&mut self) {
        if !self.finished {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Writer {
    fn create(path: PathBuf) -> io::Result<Self> {
        let mut file = File::options().read(true).write(true).create(true).truncate(true).open(&path)?;
        file.write_all(&[0; COVERED])?;
        Ok(Self { path, file, entries: Vec::new(), at: COVERED, digester: Digester::default(), finished: false })
    }

    /// 행렬을 쓰고 파일에서의 위치를 돌려준다.
    fn put(&mut self, name: String, matrix: &Matrix) -> io::Result<usize> {
        self.write(&[0; ALIGN][..self.at.next_multiple_of(ALIGN) - self.at])?;
        let start = self.at;
        self.write(matrix.bytes())?;
        let (packing, rows, cols) = (matrix.packing(), matrix.rows(), matrix.cols());
        self.entries.push((name, Entry { packing, rows, cols, start }));
        Ok(start)
    }

    /// 방금 쓴 행렬을 파일에서 읽게 한다.
    fn map(&self, matrix: &Matrix, start: usize) -> io::Result<(Arc<Mmap>, Matrix)> {
        // SAFETY: 이 부분은 다시 쓰지 않는다. 파일의 이름을 바꾸거나 지워도 연결한 내용은 남는다.
        let map = unsafe { MmapOptions::new().offset(start as u64).len(matrix.bytes().len()).map(&self.file)? };
        let map = Arc::new(map);
        let mapped = Matrix::from_bytes(matrix.packing(), matrix.rows(), matrix.cols(), map.clone(), 0);
        Ok((map, mapped.map_err(io::Error::other)?))
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.at += bytes.len();
        self.digester.add(bytes);
        Ok(())
    }

    /// 표를 쓰고 저장 장치에 다 쓰일 때까지 기다린다.
    fn finish(mut self, stamp: &str) -> io::Result<()> {
        let table = self.at as u64;
        let mut bytes = Vec::new();
        let number = |out: &mut Vec<u8>, value: usize| out.extend((value as u64).to_le_bytes());
        let text = |out: &mut Vec<u8>, text: &str| {
            number(out, text.len());
            out.extend(text.as_bytes());
        };
        text(&mut bytes, stamp);
        number(&mut bytes, self.entries.len());
        for (name, entry) in &self.entries {
            text(&mut bytes, name);
            bytes.extend(entry.packing.id().to_le_bytes());
            [entry.rows, entry.cols, entry.start].into_iter().for_each(|value| number(&mut bytes, value));
        }
        self.write(&bytes)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(MAGIC)?;
        self.file.write_all(&join(std::mem::take(&mut self.digester).finish(), table).to_le_bytes())?;
        self.file.write_all(&table.to_le_bytes())?;
        // 이름을 바꾼 뒤에 전원이 꺼져도 내용이 빈 파일이 남지 않게 한다.
        self.file.sync_all()?;
        self.finished = true;
        Ok(())
    }
}

fn word(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(std::array::from_fn(|at| bytes[at]))
}

const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const FACTOR: u64 = 0xd6e8_feb8_6659_fd93;

fn join(digest: u64, part: u64) -> u64 {
    (digest.rotate_left(23) ^ part).wrapping_mul(FACTOR)
}

/// 차례로 넘긴 내용에서 [`digest`]와 같은 값을 구한다.
pub(crate) struct Digester {
    /// 아직 값을 구하지 않은 내용. [`PART`]보다 짧다.
    rest: Vec<u8>,
    digest: u64,
}

impl Default for Digester {
    fn default() -> Self {
        Self { rest: Vec::new(), digest: SEED }
    }
}

impl Digester {
    pub(crate) fn add(&mut self, mut bytes: &[u8]) {
        while self.rest.len() + bytes.len() >= PART {
            let (now, later) = bytes.split_at(PART - self.rest.len());
            let part = if self.rest.is_empty() {
                digest_part(now)
            } else {
                self.rest.extend_from_slice(now);
                digest_part(&self.rest)
            };
            self.rest.clear();
            self.digest = join(self.digest, part);
            bytes = later;
        }
        self.rest.extend_from_slice(bytes);
    }

    pub(crate) fn finish(self) -> u64 {
        if self.rest.is_empty() { self.digest } else { join(self.digest, digest_part(&self.rest)) }
    }
}

/// 내용이 바뀌었는지 알아내는 값. 잘못 쓰이거나 상한 파일을 찾는 용도이고, 일부러 고친 것은 막지 않는다.
pub(crate) fn digest(bytes: &[u8], pool: &mut Pool) -> u64 {
    let mut parts = vec![0; bytes.len().div_ceil(PART)];
    let out = Shared::new(&mut parts);
    pool.run(&|worker| {
        for at in worker.chunks(bytes.len().div_ceil(PART), 1).flatten() {
            let part = &bytes[at * PART..bytes.len().min((at + 1) * PART)];
            // SAFETY: 조각마다 자기 자리에만 쓴다.
            let out = unsafe { out.get_mut(at..at + 1) };
            out[0] = digest_part(part);
        }
    });
    parts.into_iter().fold(SEED, join)
}

pub(crate) fn digest_part(bytes: &[u8]) -> u64 {
    let mut lanes = [1, 2, 3, 4].map(|lane: u64| SEED.wrapping_mul(lane));
    let mut add = |words: &[[u8; 8]; 4]| {
        for (lane, word) in lanes.iter_mut().zip(words) {
            *lane = join(*lane, u64::from_le_bytes(*word));
        }
    };
    let (words, rest) = bytes.as_chunks::<8>();
    let (groups, words) = words.as_chunks::<4>();
    groups.iter().for_each(&mut add);
    let mut last = [[0; 8]; 4];
    last[..words.len()].copy_from_slice(words);
    last[words.len()][..rest.len()].copy_from_slice(rest);
    add(&last);
    lanes.into_iter().fold(bytes.len() as u64, join)
}

#[cfg(test)]
mod tests {
    use std::{env, process, sync::atomic::AtomicUsize};

    use super::*;
    use crate::{gguf::Gguf, kernels::Source};

    /// 시험이 끝나면 지우는 폴더.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = env::temp_dir().join(format!("verbatim-store-{}-{index}", process::id()));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("model.gguf"), model()).unwrap();
            Self(dir)
        }

        fn model(&self) -> PathBuf {
            self.0.join("model.gguf")
        }

        fn packed(&self) -> PathBuf {
            self.0.join("packed")
        }

        fn gguf(&self) -> Gguf {
            Gguf::open(&self.model()).unwrap().with_store(&self.model(), &self.packed())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const NAMES: [&str; 2] = ["a", "b"];

    /// 64 x 16 행렬 두 개가 든 모델.
    fn model() -> Vec<u8> {
        let mut out = b"GGUF".to_vec();
        out.extend(3u32.to_le_bytes());
        [2u64, 0].iter().for_each(|n| out.extend(n.to_le_bytes()));
        for (index, name) in NAMES.iter().enumerate() {
            out.extend(1u64.to_le_bytes());
            out.extend(name.as_bytes());
            out.extend(2u32.to_le_bytes());
            [64u64, 16].iter().for_each(|n| out.extend(n.to_le_bytes()));
            out.extend(0u32.to_le_bytes());
            out.extend((index as u64 * 4096).to_le_bytes());
        }
        out.resize(out.len().next_multiple_of(32), 0);
        out.extend((0..2048u32).flat_map(|n| ((n * 37 % 101) as f32 - 50.0).to_le_bytes()));
        out
    }

    fn load(gguf: &Gguf, names: &[&str]) -> Vec<Vec<u8>> {
        let load = |pool: &mut Pool| {
            let matrix = |name: &&str| gguf.matrix(pool, 64, &[(16, (*name).to_owned())]);
            Ok(names.iter().map(matrix).collect::<Result<Vec<_>>>()?.iter().map(|m| m.bytes().to_vec()).collect())
        };
        gguf.part("decoder", &mut Pool::new(2), load).unwrap()
    }

    fn saved(folder: &Folder) -> bool {
        is_saved(&folder.model(), &folder.packed(), true)
    }

    #[test]
    fn saved_weights_are_used_as_they_are() {
        let folder = Folder::new();
        let gguf = folder.gguf();
        let weights = load(&gguf, &NAMES);
        assert!(!saved(&folder));
        let unsaved = gguf.unsaved().unwrap();
        assert_eq!(unsaved.bytes(), 2 * 2 * 2 * 272);
        unsaved.save().unwrap();
        assert!(saved(&folder) && gguf.unsaved().is_none());
        assert_eq!((gguf.take_saved(), gguf.take_saved()), (vec!["decoder"], vec![]));
        // 저장한 뒤에 다시 읽은 것과 다음에 연 것이 처음과 같고, 다시 저장할 것이 없다.
        assert_eq!(load(&gguf, &NAMES), weights);
        let next = folder.gguf();
        assert_eq!(load(&next, &NAMES), weights);
        assert!(gguf.unsaved().is_none() && next.unsaved().is_none());
        next.release_packed();
        assert_eq!(load(&next, &NAMES), weights);
    }

    #[test]
    fn a_damaged_or_foreign_file_is_replaced() {
        let folder = Folder::new();
        let first = folder.gguf();
        let weights = load(&first, &NAMES);
        first.unsaved().unwrap().save().unwrap();
        drop(first);
        let path = path(&folder.packed(), "decoder");
        let good = fs::read(&path).unwrap();
        let damaged = [Vec::new(), good[..good.len() - 1].to_vec(), [&good[..], &[0]].concat()];
        // 첫 글자, 내용의 값, 표의 위치, 가중치, 표를 한 비트씩 바꾼다.
        let flipped = [0, 8, 16, 100, good.len() - 1].map(|at| {
            let mut bytes = good.clone();
            bytes[at] ^= 1;
            bytes
        });
        for bytes in damaged.into_iter().chain(flipped) {
            fs::write(&path, &bytes).unwrap();
            let gguf = folder.gguf();
            assert_eq!(load(&gguf, &NAMES), weights);
            assert!(!path.exists(), "the bad file is removed");
            gguf.unsaved().expect("the weights are saved again").save().unwrap();
            assert_eq!(fs::read(&path).unwrap(), good);
        }
    }

    #[test]
    fn a_new_model_with_the_same_name_does_not_use_old_weights() {
        let folder = Folder::new();
        let gguf = folder.gguf();
        let weights = load(&gguf, &NAMES);
        gguf.unsaved().unwrap().save().unwrap();
        drop(gguf);
        let mut bytes = model();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x80;
        fs::write(folder.model(), bytes).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        File::options().write(true).open(folder.model()).unwrap().set_modified(later).unwrap();
        assert!(!saved(&folder));
        assert_ne!(load(&folder.gguf(), &NAMES), weights);
    }

    #[test]
    fn files_from_before_an_update_are_removed() {
        let folder = Folder::new();
        let gguf = folder.gguf();
        load(&gguf, &NAMES);
        gguf.unsaved().unwrap().save().unwrap();
        drop(gguf);
        let good = fs::read(path(&folder.packed(), "decoder")).unwrap();
        let names = || {
            let entries = fs::read_dir(folder.packed()).into_iter().flatten().flatten();
            let mut names: Vec<_> = entries.map(|entry| entry.file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        let clean = || clean(&folder.model(), &folder.packed());

        // 배치의 판이 다른 파일, 쓰다 만 파일, 더는 저장하지 않는 부분만 지운다.
        let mut old = good.clone();
        // 표식의 첫 글자.
        let table = word(&old[TABLE..]) as usize;
        old[table + 8] ^= 1;
        for (name, bytes) in [("boundary.bin", &old), ("decoder.new", &good), ("head.bin", &good)] {
            fs::write(folder.packed().join(name), bytes).unwrap();
        }
        clean();
        assert_eq!(names(), ["decoder.bin"]);
        assert!(saved(&folder));

        // 모델이 없으면 모두 지우고 폴더도 남기지 않는다.
        fs::remove_file(folder.model()).unwrap();
        clean();
        assert!(!folder.packed().exists());
    }

    #[test]
    fn a_part_that_needs_more_weights_is_saved_again() {
        let folder = Folder::new();
        let first = folder.gguf();
        load(&first, &NAMES[..1]);
        first.unsaved().unwrap().save().unwrap();
        drop(first);
        let gguf = folder.gguf();
        let weights = load(&gguf, &NAMES);
        assert_eq!(gguf.unsaved().unwrap().bytes(), 2 * 2 * 2 * 272);
        assert_eq!(load(&folder.gguf(), &NAMES), weights);
    }

    #[test]
    fn nothing_is_left_when_saving_fails() {
        // 폴더를 만들 자리에 파일이 있다.
        let folder = Folder::new();
        fs::write(folder.packed(), "").unwrap();
        let gguf = folder.gguf();
        let weights = load(&gguf, &NAMES);
        assert!(gguf.unsaved().unwrap().save().is_err());
        assert_eq!(load(&gguf, &NAMES), weights);

        // 저장하는 사이에 모델을 지웠다.
        let folder = Folder::new();
        let gguf = folder.gguf();
        load(&gguf, &NAMES);
        let unsaved = gguf.unsaved().unwrap();
        drop(gguf);
        fs::remove_file(folder.model()).unwrap();
        assert!(unsaved.save().is_err());
        assert!(!folder.packed().exists());
    }

    #[test]
    fn weights_written_while_loading_are_the_same() {
        let folder = Folder::new();
        let later = folder.gguf();
        let weights = load(&later, &NAMES);
        later.unsaved().unwrap().save().unwrap();
        drop(later);
        let file = path(&folder.packed(), "decoder");
        let expected = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();

        let gguf = folder.gguf().save_while_loading();
        assert_eq!(load(&gguf, &NAMES), weights);
        // 이름을 바꾸기 전에는 다른 곳에서 쓰지 않는다.
        assert!(!saved(&folder) && new_path(&folder.packed(), "decoder").exists());
        gguf.release_packed();
        let unsaved = gguf.unsaved().unwrap();
        assert_eq!(unsaved.bytes(), 0);
        unsaved.save().unwrap();
        assert!(saved(&folder) && gguf.unsaved().is_none() && gguf.take_saved().is_empty());
        assert_eq!(fs::read(&file).unwrap(), expected);
        assert_eq!(load(&folder.gguf().save_while_loading(), &NAMES), weights);
    }

    #[test]
    fn weights_that_are_never_saved_leave_no_file() {
        let folder = Folder::new();
        let new = new_path(&folder.packed(), "decoder");
        let open = || {
            let gguf = folder.gguf().save_while_loading();
            let weights = load(&gguf, &NAMES);
            assert!(new.exists());
            (gguf, weights)
        };
        // 저장하지 않기로 한 때. 모델은 그 뒤에도 쓸 수 있다.
        let (gguf, _) = open();
        drop(gguf.unsaved());
        assert!(!new.exists() && !saved(&folder));
        drop(gguf);
        // 저장할지 정하기 전에 모델을 닫은 때.
        let (gguf, weights) = open();
        drop(gguf);
        assert!(!new.exists() && !saved(&folder));

        let (gguf, _) = open();
        gguf.unsaved().unwrap().save().unwrap();
        assert!(saved(&folder));
        assert_eq!(load(&folder.gguf(), &NAMES), weights);
    }

    #[test]
    fn a_write_that_fails_halfway_leaves_no_file_and_the_right_weights() {
        let folder = Folder::new();
        let mut store = Store::open(&folder.model(), &folder.packed()).unwrap();
        store.save_while_loading();
        let store = Arc::new(store);
        let mut pool = Pool::new(1);
        let matrix = |value: f32| Matrix::pack(&mut Pool::new(1), 64, &[(16, Source::F32(&[value; 1024]))]).unwrap();
        let (first, second) = (matrix(1.0), matrix(2.0));
        store.begin("decoder", &mut pool);
        let written = store.add("a".to_owned(), first.clone());
        // 읽기만 되는 파일로 바꿔 다음 쓰기가 실패하게 한다.
        let file = File::open(new_path(&folder.packed(), "decoder")).unwrap();
        store.state().loading.as_mut().unwrap().out.as_mut().unwrap().file = file;
        let kept = store.add("b".to_owned(), second.clone());
        store.end(true);
        assert!(written.bytes() == first.bytes() && kept.bytes() == second.bytes());
        assert!(store.unsaved().is_none());
        assert_eq!(fs::read_dir(folder.packed()).unwrap().count(), 0);
    }

    #[test]
    fn a_folder_that_cannot_be_written_leaves_the_weights_in_memory() {
        let folder = Folder::new();
        let weights = load(&folder.gguf(), &NAMES);
        fs::write(folder.packed(), "").unwrap();
        let gguf = folder.gguf().save_while_loading();
        assert_eq!(load(&gguf, &NAMES), weights);
        assert!(gguf.unsaved().unwrap().save().is_err());
    }

    #[test]
    fn a_failed_load_is_not_saved() {
        let folder = Folder::new();
        let gguf = folder.gguf();
        let result: Result<()> = gguf.part("decoder", &mut Pool::new(1), |pool| {
            gguf.matrix(pool, 64, &[(16, "a".to_owned())])?;
            Err("broken".into())
        });
        assert!(result.is_err() && gguf.unsaved().is_none());

        // 여는 동안 쓰던 파일도 남기지 않는다.
        let gguf = folder.gguf().save_while_loading();
        let result: Result<()> = gguf.part("decoder", &mut Pool::new(1), |pool| {
            gguf.matrix(pool, 64, &[(16, "a".to_owned())])?;
            Err("broken".into())
        });
        assert!(result.is_err() && gguf.unsaved().is_none());
        assert_eq!(fs::read_dir(folder.packed()).unwrap().count(), 0);
    }

    #[test]
    fn the_digest_does_not_depend_on_the_threads() {
        let bytes: Vec<u8> = (0..PART * 2 + 13).map(|n| (n * 31 % 251) as u8).collect();
        assert_eq!(digest(&bytes, &mut Pool::new(1)), digest(&bytes, &mut Pool::new(3)));
        let matrix = Matrix::pack(&mut Pool::new(1), 32, &[(8, Source::F32(&[1.0; 256]))]).unwrap();
        assert_eq!(matrix.packing().id(), Packing::Q8.id());
    }
}
