//! 모델 하나에 필요한 것이 모두 든 파일. 만들고 나면 받은 GGUF가 없어도 모델을 연다.
//!
//! 가중치는 커널이 읽는 순서로 놓여 있고, 나머지는 GGUF에 있던 그대로다. 정수는 모두 little endian이다.
//!
//! ```text
//!   0..8   "VERBMODL"
//!   8..16  16..64와 표에서 구한 값
//!  16..24  표의 위치(u64)
//!  24..32  파일의 크기(u64)
//!  32..64  받은 GGUF의 SHA-256
//!  64..    64바이트로 정렬한 내용들
//!  표      여는 방법의 번호(u32), 내용의 수(u64)
//!          내용마다 이름의 길이(u64)와 이름, 형식(u32), 축의 수(u32)와 축마다의 크기(u64), 위치(u64), 바이트 수(u64),
//!          내용에서 구한 값(u64)
//! ```
//!
//! # 형식
//!
//! 내용마다 형식의 번호와 바이트 수를 따로 적으므로, 비트 수나 배율 하나를 함께 쓰는 값의 수가 다른 가중치를 한 파일에 섞을 수 있다.
//!
//! | 번호 | 내용 |
//! | --- | --- |
//! | 0~99 | GGUF의 텐서. 번호도 GGUF의 것이고, 축은 GGUF의 순서다 |
//! | 100~199 | 다시 놓은 행렬. 100에 `Packing::id`를 더한 것이고, 축은 출력과 입력의 크기다 |
//! | 200 | GGUF의 머리 부분: 설정값, 토큰, 텐서의 이름과 모양 |
//!
//! 배치를 바꾸면 새 번호를 쓴다. 앞의 번호를 읽는 코드를 남겨 두는 한 이미 만든 파일을 계속 쓸 수 있다.
//!
//! # 열 수 없는 파일
//!
//! 받은 GGUF는 이미 지웠으므로 [`Unfit`]의 셋을 가려야 한다. 깨진 것만 지워도 된다. 모르는 형식의 번호가 있으면 더 새로운 앱이 만든
//! 것이고, 그 앱에서는 멀쩡히 열린다.
//!
//! 앞 64바이트의 모양이나 값을 구하는 계산(`digest`)을 바꾸면 `MAGIC`도 바꾼다. 그러지 않으면 옛 앱은 봉인이 틀렸다고 보고 지운다.
//!
//! 모델을 여는 코드가 GGUF에서 전에 읽지 않던 텐서를 읽거나 행렬을 다르게 묶으면, 이미 만든 파일에는 그것이 없다. 사용자가 몇 GB를 다시
//! 받아야 하므로 먼저 알리고, [`OPENING`]을 올린다. `nn/tests/bundle.rs`가 모델마다 파일에 든 것을 저장소의 목록과 비교한다.

use std::{
    collections::HashMap,
    fmt,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use memmap2::{Mmap, MmapOptions};

use crate::{
    Result,
    gguf::{Kind, Reader},
    kernels::{Matrix, Packing, Pool},
    store::{Digester, PART, digest},
};

const MAGIC: &[u8; 8] = b"VERBMODL";
/// 앞에서 구한 값이 덮는 범위의 시작.
const COVERED: usize = 16;
const START: usize = 64;
const ALIGN: usize = 64;
const PACKED: u32 = 100;
const HEAD: u32 = 200;
/// 머리 부분의 이름. 텐서의 이름과 겹치지 않는다.
const HEAD_NAME: &str = "gguf head";
/// 이보다 큰 GGUF 텐서는 토큰마다 한 줄씩만 읽는다. 열 때마다 모두 읽어 확인하지 않고, 만든 직후와 가끔([`check_large`]) 확인한다.
const LARGE: usize = 64 << 20;

/// 받은 파일의 SHA-256.
pub type Origin = [u8; 32];

/// 모델을 여는 방법의 번호. 파일에 들어가는 것의 이름, 묶는 방법, 모양이 바뀌면 올린다.
const OPENING: u32 = 1;

/// 만든 파일을 열지 못한 까닭.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// 내용이 깨졌다. 지우고 모델을 다시 받아야 한다.
    Damaged,
    /// 더 새로운 앱이 만들었다. 지우지 말고 앱을 업데이트해야 한다.
    Newer,
    /// 이 앱에 필요한 것이 들어 있지 않다. 모델을 다시 받아야 한다.
    Outdated,
}

impl fmt::Display for Unfit {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Damaged => "the model file is damaged",
            Self::Newer => "the model file was made by a newer version",
            Self::Outdated => "the model file lacks something this version needs",
        })
    }
}

impl std::error::Error for Unfit {}

/// 어떤 GGUF에서 만든 파일인지. 이 형식의 파일이 아니거나 도중에 끊긴 것이면 `None`. 내용이 깨진 것은 알지 못한다.
pub fn origin(path: &Path) -> Option<Origin> {
    let mut file = File::open(path).ok()?;
    let mut start = [0; START];
    file.read_exact(&mut start).ok()?;
    let whole = word(&start[24..]) == file.metadata().ok()?.len();
    (is_bundle(&start) && whole).then(|| start[32..].try_into().ok())?
}

/// 큰 텐서를 확인한 결과.
#[derive(Debug)]
pub enum Large {
    /// 모두 만들 때와 같다. 읽은 바이트 수다.
    Same(u64),
    /// `go_on`이 거짓이어서 멈췄다.
    Stopped,
    /// 다르게 읽혔거나 저장 장치가 읽지 못했다. 메모리에 있던 사본만 상했을 수 있으므로 [`Suspect::is_damaged`]로 다시 본다.
    Differs(Suspect),
}

/// 만들 때와 다르게 읽혔거나 읽지 못한 텐서.
#[derive(Debug)]
pub struct Suspect {
    file: File,
    data: Range<usize>,
    check: u64,
}

/// 열 때 확인하지 않는 큰 텐서가 만들 때와 같은지 확인한다. 머리와 표는 열 때 확인하므로, 여기서 다르면 오류만 돌려준다.
///
/// 파일이 1 GB를 넘을 수 있으므로 스레드 하나로 조금씩 읽는다. 읽을 때마다 `go_on`을 부르고, 거짓이면 멈춘다.
pub fn check_large(path: &Path, go_on: &dyn Fn() -> bool) -> Result<Large> {
    check_above(path, LARGE, go_on)
}

fn check_above(path: &Path, size: usize, go_on: &dyn Fn() -> bool) -> Result<Large> {
    let mut file = File::open(path)?;
    // SAFETY: 이름을 붙인 파일은 다시 쓰지 않는다. 지워도 연결한 내용은 남는다.
    let entries = Bundle::open(Arc::new(unsafe { Mmap::map(&file)? }))?.entries;
    let mut bytes = 0;
    for Entry { data, check, .. } in entries.into_values().filter(|entry| entry.is_row_by_row(size)) {
        match is_same(&mut file, &data, check, go_on)? {
            None => return Ok(Large::Stopped),
            Some(true) => bytes += data.len() as u64,
            Some(false) => return Ok(Large::Differs(Suspect { file, data, check })),
        }
    }
    Ok(Large::Same(bytes))
}

impl Suspect {
    /// 다시 읽어도 다르거나 읽지 못하는지 여부. 멈췄으면 `None`이다.
    ///
    /// 메모리에 있던 사본만 상한 것을 가리려고 되도록 저장 장치에서 읽는다. 모델이 쓰는 부분은 메모리에서 비울 수 없으므로 닫은 뒤에
    /// 부른다. 그래도 저장 장치에서 읽었는지는 알 수 없으므로 파일을 지울 근거로 쓰지 않는다.
    pub fn is_damaged(mut self, go_on: &dyn Fn() -> bool) -> Result<Option<bool>> {
        forget(&self.file, 0, 0);
        // 모델을 닫은 직후에는 비워지지 않는 일이 있다.
        std::thread::sleep(std::time::Duration::from_millis(100));
        forget(&self.file, 0, 0);
        Ok(is_same(&mut self.file, &self.data, self.check, go_on)?.map(|same| !same))
    }
}

/// 다음에는 저장 장치에서 읽도록 파일을 메모리에서 비운다. 모두 비워졌으면 true.
///
/// 이 파일로 연 모델이 있으면 비워지지 않는다. FUSE에서는 비워졌는지 알 수 없어 false다. Linux가 아닌 PC에서는 비워진 것으로 본다.
pub fn evict(path: &Path) -> io::Result<bool> {
    let file = File::open(path)?;
    if is_layered(&file)? {
        forget(&file, 0, 0);
        return Ok(false);
    }
    // 방금 닫은 모델이 쓰던 부분이나 막 쓴 파일은 바로 비워지지 않는다.
    for _ in 0..10 {
        forget(&file, 0, 0);
        if !is_cached(&file)? {
            return Ok(true);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(false)
}

/// 다른 파일 시스템의 위에 있는 FUSE의 파일인지 여부. 기기에 따라 Android의 외부 저장소가 그렇다. 그 아래의 파일이 메모리에 있어도 앱은
/// 비우지도 알지도 못한다.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn is_layered(file: &File) -> io::Result<bool> {
    use std::{mem::MaybeUninit, os::fd::AsRawFd};
    // linux/magic.h의 FUSE_SUPER_MAGIC
    const FUSE: i64 = 0x6573_5546;
    let mut stat = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: 열린 파일의 번호와 쓸 수 있는 자리를 넘긴다. 0을 돌려주면 stat이 채워져 있다.
    let stat = unsafe {
        if libc::fstatfs(file.as_raw_fd(), stat.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        stat.assume_init()
    };
    Ok(stat.f_type as i64 == FUSE)
}

#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn is_layered(_file: &File) -> io::Result<bool> {
    Ok(false)
}

/// 파일의 일부라도 메모리에 있는지 여부. 쓸 수 없는 파일은 kernel이 모두 있다고 답한다.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn is_cached(file: &File) -> io::Result<bool> {
    // SAFETY: 내용은 읽지 않고 주소만 넘긴다.
    let map = unsafe { Mmap::map(file)? };
    // SAFETY: 포인터를 받지 않는다.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
    let mut pages = vec![0u8; map.len().div_ceil(page)];
    // SAFETY: map은 살아 있고, pages에는 그 범위의 page마다 한 자리가 있다.
    if unsafe { libc::mincore(map.as_ptr().cast_mut().cast(), map.len(), pages.as_mut_ptr().cast()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // 값의 마지막 bit만 정해져 있다.
    Ok(pages.iter().any(|page| page & 1 == 1))
}

#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn is_cached(_file: &File) -> io::Result<bool> {
    Ok(false)
}

/// 파일의 `range`가 `check`를 구한 때와 같은지 여부. 저장 장치가 읽지 못한 것도 다른 것으로 본다. 멈췄으면 `None`이다.
fn is_same(file: &mut File, range: &Range<usize>, check: u64, go_on: &dyn Fn() -> bool) -> io::Result<Option<bool>> {
    /// 저장 장치의 오류. 상한 자리는 조용히 바뀌는 대신 이 오류를 낸다.
    const EIO: i32 = 5;
    match read_digest(file, range, go_on) {
        Err(e) if cfg!(unix) && e.raw_os_error() == Some(EIO) => Ok(Some(false)),
        read => Ok(read?.map(|found| found == check)),
    }
}

/// 파일의 `range`에서 구한 값. `go_on`이 거짓이면 멈추고 `None`이다.
fn read_digest(file: &mut File, range: &Range<usize>, go_on: &dyn Fn() -> bool) -> io::Result<Option<u64>> {
    let mut digester = Digester::default();
    let mut buffer = vec![0; PART];
    file.seek(SeekFrom::Start(range.start as u64))?;
    for start in range.clone().step_by(PART) {
        if !go_on() {
            return Ok(None);
        }
        let part = &mut buffer[..PART.min(range.end - start)];
        file.read_exact(part)?;
        forget(file, start, part.len());
        digester.add(part);
    }
    Ok(Some(digester.finish()))
}

/// 읽은 부분을 운영체제가 메모리에 남겨 두지 않게 해서 다른 파일의 자리를 빼앗지 않는다. 열려 있는 모델이 쓰는 부분은 그대로 남는다.
/// `len`이 0이면 파일의 끝까지다.
fn forget(file: &File, start: usize, len: usize) {
    // 일부만 걸친 쪽은 비우지 않으므로 앞쪽을 쪽의 경계로 넓힌다. 뒤에 걸친 쪽은 다음 것이 비운다.
    const PAGE: usize = 64 << 10;
    let (start, len) = (start / PAGE * PAGE, if len == 0 { 0 } else { start % PAGE + len });
    // SAFETY: 열린 파일의 번호만 넘긴다. 실패해도 메모리에 남을 뿐이다.
    #[cfg(any(target_os = "android", target_os = "linux"))]
    unsafe {
        use std::os::fd::AsRawFd;
        libc::posix_fadvise(file.as_raw_fd(), start as _, len as _, libc::POSIX_FADV_DONTNEED);
    }
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    let _ = (file, start, len);
}

pub(crate) fn is_bundle(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

fn word(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(std::array::from_fn(|at| bytes[at]))
}

#[derive(Clone, Debug)]
struct Entry {
    format: u32,
    shape: Vec<usize>,
    data: Range<usize>,
    check: u64,
}

impl Entry {
    /// 한 줄씩만 읽는 텐서인지 여부. `size`보다 큰 GGUF 텐서다.
    fn is_row_by_row(&self, size: usize) -> bool {
        self.format < PACKED && self.data.len() > size
    }
}

pub(crate) struct Bundle {
    map: Arc<Mmap>,
    entries: HashMap<String, Entry>,
    opening: u32,
}

/// GGUF의 텐서 하나.
pub(crate) struct Plain<'a> {
    pub name: &'a str,
    pub kind: Kind,
    pub shape: &'a [usize],
    pub data: Range<usize>,
}

impl Bundle {
    pub(crate) fn open(map: Arc<Mmap>) -> Result<Self> {
        let table = sealed_table(&map).ok_or(Unfit::Damaged)?;
        // 봉인이 맞으면 쓴 그대로다. 그런데도 읽지 못하면 이 앱이 모르는 것이 들어 있다.
        let (opening, entries) = read_table(&map, table).ok_or(Unfit::Newer)?;
        Ok(Self { map, entries, opening })
    }

    /// 모델을 여는 데 필요한 것이 없을 때의 까닭.
    pub(crate) fn lack(&self) -> Unfit {
        if self.opening > OPENING { Unfit::Newer } else { Unfit::Outdated }
    }

    /// 들어 있는 것의 이름, 형식, 모양. 이름의 순서다.
    pub(crate) fn contents(&self) -> Vec<String> {
        let mut lines: Vec<_> =
            self.entries.iter().map(|(name, entry)| format!("{name}\t{}\t{:?}", entry.format, entry.shape)).collect();
        lines.sort_unstable();
        lines
    }

    /// GGUF의 머리 부분이 있는 자리. 바로 해석하므로 깨지지 않았는지 먼저 확인한다.
    pub(crate) fn head(&self) -> Result<Range<usize>> {
        let entry = self.entries.get(HEAD_NAME).filter(|entry| entry.format == HEAD).ok_or_else(|| self.lack())?;
        let mut digester = Digester::default();
        digester.add(&self.map[entry.data.clone()]);
        if digester.finish() == entry.check { Ok(entry.data.clone()) } else { Err(Unfit::Damaged.into()) }
    }

    pub(crate) fn origin(&self) -> Origin {
        std::array::from_fn(|at| self.map[32 + at])
    }

    pub(crate) fn plain(&self) -> impl Iterator<Item = Plain<'_>> {
        self.entries.iter().filter_map(|(name, entry)| {
            let kind = Kind::from_id(entry.format)?;
            Some(Plain { name, kind, shape: &entry.shape, data: entry.data.clone() })
        })
    }

    pub(crate) fn matrix(&self, name: &str, rows: usize, cols: usize) -> Result<Matrix> {
        let entry = self.entries.get(name).filter(|entry| entry.shape == [rows, cols]);
        let packing = entry.and_then(|entry| Some((entry, Packing::from_id(entry.format.checked_sub(PACKED)?)?)));
        let (entry, packing) = packing.ok_or_else(|| self.lack())?;
        Matrix::from_bytes(packing, rows, cols, self.map.clone(), entry.data.start)
    }

    /// 내용이 만들 때와 같은지 확인한다. `all`이 아니면 한 줄씩만 읽는 큰 텐서는 뺀다.
    pub(crate) fn check(&self, pool: &mut Pool, all: bool) -> Result<()> {
        for entry in self.entries.values() {
            let skipped = entry.format == HEAD || !all && entry.is_row_by_row(LARGE);
            if !skipped && digest(&self.map[entry.data.clone()], pool) != entry.check {
                return Err(Unfit::Damaged.into());
            }
        }
        Ok(())
    }
}

/// 앞부분과 표가 만들 때와 같은지 확인하고 표의 위치를 돌려준다.
fn sealed_table(bytes: &[u8]) -> Option<usize> {
    let start = bytes.get(..START).filter(|start| is_bundle(start))?;
    let table = usize::try_from(word(&start[16..])).ok()?;
    let end = bytes.get(table..).filter(|_| table >= START && word(&start[24..]) == bytes.len() as u64)?;
    (word(&start[8..]) == seal(&start[COVERED..], end)).then_some(table)
}

/// 표를 읽고, 내용이 모두 파일 안에 있고 아는 형식인지 확인한다.
fn read_table(bytes: &[u8], table: usize) -> Option<(u32, HashMap<String, Entry>)> {
    let mut reader = Reader { bytes, at: table };
    let opening = reader.u32().ok()?;
    let count = reader.size().ok()?;
    let mut entries = HashMap::new();
    for _ in 0..count {
        let name = reader.text().ok()?;
        let name = std::str::from_utf8(&bytes[name]).ok()?.to_owned();
        let format = reader.u32().ok()?;
        let axes = reader.u32().ok()?;
        let shape = (0..axes).map(|_| reader.size().ok()).collect::<Option<Vec<_>>>()?;
        let (start, len) = (reader.size().ok()?, reader.size().ok()?);
        let check = word(reader.take(8).ok()?);
        let data = start..start.checked_add(len)?;
        let count = shape.iter().try_fold(1usize, |count, &size| count.checked_mul(size))?;
        let expected = match format.checked_sub(PACKED) {
            None => Kind::from_id(format)?.bytes(count)?,
            Some(_) if format == HEAD => len,
            Some(id) => {
                let &[rows, cols] = &shape[..] else { return None };
                Packing::from_id(id)?.size(rows, cols)
            }
        };
        if len != expected || start < START || !start.is_multiple_of(ALIGN) || data.end > table {
            return None;
        }
        entries.insert(name, Entry { format, shape, data, check });
    }
    (reader.at == bytes.len()).then_some((opening, entries))
}

/// 앞부분과 표에서 구한 값.
fn seal(start: &[u8], table: &[u8]) -> u64 {
    let mut digester = Digester::default();
    digester.add(start);
    digester.add(table);
    digester.finish()
}

/// 파일을 차례로 쓴다. [`finish`](Self::finish)로 마치지 않고 버리면 쓰던 파일을 지운다.
pub(crate) struct Writer {
    path: PathBuf,
    to: PathBuf,
    origin: Origin,
    file: File,
    entries: Vec<(String, Entry)>,
    at: usize,
    finished: bool,
}

impl Drop for Writer {
    fn drop(&mut self) {
        if !self.finished {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// 다 쓰기 전의 파일.
pub fn unfinished(to: &Path) -> PathBuf {
    to.with_added_extension("new")
}

impl Writer {
    pub(crate) fn create(to: &Path, origin: Origin) -> io::Result<Self> {
        let path = unfinished(to);
        let mut file = File::options().read(true).write(true).create(true).truncate(true).open(&path)?;
        file.write_all(&[0; START])?;
        Ok(Self { path, to: to.to_owned(), origin, file, entries: Vec::new(), at: START, finished: false })
    }

    /// 내용 하나를 쓴다. `fill`은 받은 함수로 바이트를 차례로 넘긴다.
    fn put(
        &mut self,
        name: &str,
        format: u32,
        shape: &[usize],
        fill: impl FnOnce(&mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()>,
    ) -> io::Result<usize> {
        let start = self.at.next_multiple_of(ALIGN);
        self.file.write_all(&[0; ALIGN][..start - self.at])?;
        self.at = start;
        let mut digester = Digester::default();
        fill(&mut |bytes| {
            self.file.write_all(bytes)?;
            self.at += bytes.len();
            digester.add(bytes);
            Ok(())
        })?;
        let entry = Entry { format, shape: shape.to_vec(), data: start..self.at, check: digester.finish() };
        self.entries.push((name.to_owned(), entry));
        Ok(start)
    }

    /// 행렬을 쓰고, 메모리 대신 그 파일을 읽는 행렬을 돌려준다.
    pub(crate) fn matrix(&mut self, name: &str, matrix: &Matrix) -> io::Result<(Arc<Mmap>, Matrix)> {
        let (packing, shape) = (matrix.packing(), [matrix.rows(), matrix.cols()]);
        let start = self.put(name, PACKED + packing.id(), &shape, |write| write(matrix.bytes()))?;
        // SAFETY: 이 부분은 다시 쓰지 않는다. 파일의 이름을 바꾸거나 지워도 연결한 내용은 남는다.
        let map = unsafe { MmapOptions::new().offset(start as u64).len(matrix.bytes().len()).map(&self.file)? };
        let map = Arc::new(map);
        let mapped = Matrix::from_bytes(packing, matrix.rows(), matrix.cols(), map.clone(), 0);
        Ok((map, mapped.map_err(io::Error::other)?))
    }

    pub(crate) fn plain(
        &mut self,
        name: &str,
        kind: Kind,
        shape: &[usize],
        fill: impl FnOnce(&mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.put(name, kind.id(), shape, fill).map(|_| ())
    }

    pub(crate) fn head(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.put(HEAD_NAME, HEAD, &[], |write| write(bytes)).map(|_| ())
    }

    /// 표를 쓰고, 저장 장치에 다 쓰일 때까지 기다린 뒤 모두 다시 읽어 확인하고 이름을 붙인다. 다시 읽는 것은 운영체제가 메모리에 남겨 둔
    /// 것일 수 있어, 쓰는 과정의 잘못은 찾아도 저장 장치에 잘못 적힌 것까지 모두 찾지는 못한다. `wanted`가 false면 남기지 않는다.
    pub(crate) fn finish(mut self, pool: &mut Pool, wanted: impl FnOnce() -> bool) -> Result<()> {
        let mut table = Vec::new();
        let number = |out: &mut Vec<u8>, value: usize| out.extend((value as u64).to_le_bytes());
        table.extend(OPENING.to_le_bytes());
        number(&mut table, self.entries.len());
        for (name, entry) in &self.entries {
            number(&mut table, name.len());
            table.extend(name.as_bytes());
            table.extend(entry.format.to_le_bytes());
            table.extend((entry.shape.len() as u32).to_le_bytes());
            entry.shape.iter().for_each(|&size| number(&mut table, size));
            number(&mut table, entry.data.start);
            number(&mut table, entry.data.len());
            table.extend(entry.check.to_le_bytes());
        }
        self.file.write_all(&table)?;
        let mut start = Vec::new();
        number(&mut start, self.at);
        number(&mut start, self.at + table.len());
        start.extend(self.origin);
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(MAGIC)?;
        self.file.write_all(&seal(&start, &table).to_le_bytes())?;
        self.file.write_all(&start)?;
        self.file.sync_all()?;
        // SAFETY: 이제부터 이 파일을 고치지 않는다.
        let map = Arc::new(unsafe { Mmap::map(&self.file)? });
        let bundle = Bundle::open(map)?;
        bundle.head()?;
        bundle.check(pool, true)?;
        if !wanted() {
            return Err("the model was deleted".into());
        }
        fs::rename(&self.path, &self.to)?;
        self.finished = true;
        // 바뀐 이름이 저장되기 전에 부르는 쪽이 GGUF를 지우지 않게 한다. 폴더를 열 수 없는 운영체제에서는 하지 않는다.
        if let Some(Ok(dir)) = self.to.parent().map(File::open) {
            // 폴더에는 쓸 수 없는 파일 시스템도 있다. 거기서도 이름을 바꾼 것이 GGUF를 지우는 것보다 먼저 적힌다.
            let unsupported =
                |e: &io::Error| matches!(e.kind(), io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported);
            dir.sync_all().or_else(|e| if unsupported(&e) { Ok(()) } else { Err(e) })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process, sync::atomic::AtomicUsize};

    use super::*;
    use crate::gguf::Gguf;

    const ORIGIN: Origin = [7; 32];

    /// 시험이 끝나면 지우는 폴더.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = env::temp_dir().join(format!("verbatim-bundle-{}-{index}", process::id()));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("model.gguf"), model()).unwrap();
            Self(dir)
        }

        fn gguf(&self) -> PathBuf {
            self.0.join("model.gguf")
        }

        fn bundle(&self) -> PathBuf {
            self.0.join("model.bundle")
        }

        fn make(&self) -> Vec<Vec<f32>> {
            let gguf = Gguf::open(&self.gguf()).unwrap().make_bundle(&self.gguf(), &self.bundle(), ORIGIN);
            let values = read(&gguf);
            let unsaved = gguf.unsaved().unwrap();
            assert_eq!(unsaved.bytes(), gguf_head(&gguf) + 64 * 4 + 16 * 64 / 32 * 18);
            unsaved.save().unwrap();
            assert!(gguf.unsaved().is_none());
            // 만든 뒤에도 이미 연 것은 그대로 쓴다.
            assert_eq!(read(&gguf), values);
            values
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 64 x 16인 f32 텐서 네 개와 길이가 64인 텐서 하나, 설정값 하나가 든 모델. 마지막 것은 쓰지 않는다.
    fn model() -> Vec<u8> {
        let mut out = b"GGUF".to_vec();
        out.extend(3u32.to_le_bytes());
        [6u64, 1].iter().for_each(|n| out.extend(n.to_le_bytes()));
        let text = |out: &mut Vec<u8>, text: &str| {
            out.extend((text.len() as u64).to_le_bytes());
            out.extend(text.as_bytes());
        };
        text(&mut out, "name");
        out.extend(8u32.to_le_bytes());
        text(&mut out, "작은 모델");
        for (index, name) in ["a", "b", "grid", "table", "norm", "unused"].iter().enumerate() {
            text(&mut out, name);
            let shape: &[u64] = if *name == "norm" { &[64] } else { &[64, 16] };
            out.extend((shape.len() as u32).to_le_bytes());
            shape.iter().for_each(|n| out.extend(n.to_le_bytes()));
            out.extend(0u32.to_le_bytes());
            out.extend((index as u64 * 4096).to_le_bytes());
        }
        out.resize(out.len().next_multiple_of(32), 0);
        // 뒤의 두 행렬은 4비트 눈금 위에 있다.
        out.extend((0..6 * 1024u32).flat_map(|n| ((n * 37 % 16) as f32 - 8.0).to_le_bytes()));
        out
    }

    /// 모델을 여는 코드처럼 필요한 것을 모두 읽는다.
    fn read(gguf: &Gguf) -> Vec<Vec<f32>> {
        let mut pool = Pool::new(2);
        let stacked = gguf.matrix(&mut pool, 64, &[(16, "a".to_owned()), (16, "b".to_owned())]).unwrap();
        let grid = gguf.grid_matrix(&mut pool, 64, &[(16, "grid".to_owned())]).unwrap();
        assert_eq!(grid.packing(), Packing::S4);
        let table = gguf.grid_table("table", &[64, 16]).unwrap();
        let mut rows: Vec<Vec<f32>> = Vec::new();
        for index in 0..32 {
            let mut row = vec![0.0; 64];
            stacked.row(index, &mut row);
            rows.push(row.clone());
            if index < 16 {
                grid.row(index, &mut row);
                rows.push(row.clone());
                table.row(index, &mut row);
                rows.push(row);
            }
        }
        rows.push(gguf.floats("norm", &[64]).unwrap().to_vec());
        assert_eq!(gguf.text("name").unwrap(), "작은 모델");
        rows
    }

    fn gguf_head(gguf: &Gguf) -> u64 {
        gguf.head_bytes() as u64
    }

    #[test]
    fn a_bundle_opens_without_the_gguf() {
        let folder = Folder::new();
        assert_eq!(origin(&folder.gguf()), None);
        let values = folder.make();
        assert_eq!(origin(&folder.bundle()), Some(ORIGIN));
        fs::remove_file(folder.gguf()).unwrap();
        let gguf = Gguf::open(&folder.bundle()).unwrap();
        gguf.check(&mut Pool::new(2)).unwrap();
        assert_eq!(read(&gguf), values);
        gguf.release_packed();
        assert_eq!(read(&gguf), values);
        // 모양은 알지만 원본은 없다.
        assert_eq!(gguf.tensor("a").unwrap().shape, [64, 16]);
        assert!(gguf.source("a", &[64, 16]).is_err() && gguf.floats("unused", &[64, 16]).is_err());
        assert!(gguf.unsaved().is_none());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    /// 읽어 둔 지시문의 상태는 만드는 동안, 만들지 않고 GGUF로 열 때, 만든 뒤에 모두 같은 것을 쓴다.
    #[test]
    fn prefixes_are_shared_before_and_after() {
        let folder = Folder::new();
        let stamp = |gguf: Gguf, path: &Path| {
            gguf.keep_prefixes(path, Some(ORIGIN), &folder.0).place().unwrap().stamp.to_owned()
        };
        let open = |path: &Path| Gguf::open(path).unwrap();
        let making = stamp(open(&folder.gguf()).make_bundle(&folder.gguf(), &folder.bundle(), ORIGIN), &folder.gguf());
        let plain = stamp(open(&folder.gguf()), &folder.gguf());
        folder.make();
        let made = stamp(open(&folder.bundle()), &folder.bundle());
        assert_eq!((&making, &plain), (&made, &made));
        // 다른 파일이면 다르다.
        let other = open(&folder.gguf()).keep_prefixes(&folder.gguf(), Some([8; 32]), &folder.0);
        assert_ne!(other.place().unwrap().stamp, made);
    }

    #[test]
    fn a_damaged_bundle_is_told_apart() {
        let folder = Folder::new();
        folder.make();
        let good = fs::read(folder.bundle()).unwrap();
        let damaged = |bytes: &[u8]| {
            fs::write(folder.bundle(), bytes).unwrap();
            let opened = Gguf::open(&folder.bundle()).and_then(|gguf| gguf.check(&mut Pool::new(2)));
            opened.expect_err("the damage is found").downcast_ref::<Unfit>() == Some(&Unfit::Damaged)
        };
        for at in (8..good.len()).step_by(37).chain([16, 24, 63, good.len() - 1]) {
            let mut bytes = good.clone();
            bytes[at] ^= 1;
            // 내용 사이의 빈자리는 읽지 않으므로 바뀌어도 된다.
            fs::write(folder.bundle(), &bytes).unwrap();
            let gguf = Gguf::open(&folder.bundle());
            if !gguf.is_ok_and(|gguf| gguf.check(&mut Pool::new(2)).is_ok()) {
                assert!(damaged(&bytes), "{at}");
            }
        }
        for len in [64, 100, good.len() - 1] {
            assert!(damaged(&good[..len]), "{len}");
            assert_eq!(origin(&folder.bundle()), None);
        }
        assert!(damaged(&[&good[..], &[0]].concat()));
    }

    /// 열 때 확인하지 않는 텐서의 어느 바이트가 바뀌어도 찾는다. 그보다 작은 것은 열 때 확인하므로 읽지 않는다.
    #[test]
    fn damage_in_a_large_tensor_is_found_by_reading_it_all() {
        let folder = Folder::new();
        folder.make();
        // 큰 것으로 볼 텐서는 "table" 하나다.
        const SIZE: usize = 512;
        let map = |path: &Path| Arc::new(unsafe { Mmap::map(&File::open(path).unwrap()).unwrap() });
        let entries = Bundle::open(map(&folder.bundle())).unwrap().entries;
        let large: Vec<_> = entries.values().filter(|entry| entry.is_row_by_row(SIZE)).collect();
        let &[Entry { data, .. }] = &large[..] else { panic!("{entries:?}") };
        let check = || check_above(&folder.bundle(), SIZE, &|| true).unwrap();
        assert!(matches!(check(), Large::Same(bytes) if bytes == data.len() as u64));
        assert!(matches!(check_large(&folder.bundle(), &|| true).unwrap(), Large::Same(0)));

        let good = fs::read(folder.bundle()).unwrap();
        // 연 파일이 바뀌도록 지우지 않고 고쳐 쓴다.
        let write = |bytes: &[u8]| {
            File::options().write(true).open(folder.bundle()).unwrap().write_all(bytes).unwrap();
        };
        let spoil = |at: usize| {
            let mut bytes = good.clone();
            bytes[at] ^= 1;
            write(&bytes);
        };
        let suspect = || match check() {
            Large::Differs(suspect) => suspect,
            other => panic!("{other:?}"),
        };
        for at in [data.start, data.start + data.len() / 2, data.end - 1] {
            spoil(at);
            assert_eq!(suspect().is_damaged(&|| true).unwrap(), Some(true), "{at}");
        }
        assert_eq!(suspect().is_damaged(&|| false).unwrap(), None);
        // 한 번만 다르게 읽힌 것은 상한 것이 아니다.
        let once = suspect();
        write(&good);
        assert_eq!(once.is_damaged(&|| true).unwrap(), Some(false));
        // 표가 다른 것은 열 때 다룬다.
        spoil(20);
        assert!(check_above(&folder.bundle(), SIZE, &|| true).is_err());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_file_in_use_is_not_evicted() {
        let folder = Folder::new();
        folder.make();
        let file = File::open(folder.bundle()).unwrap();
        file.sync_all().unwrap();
        // SAFETY: 시험하는 동안 파일을 고치지 않는다.
        let map = unsafe { Mmap::map(&file).unwrap() };
        assert!(map.starts_with(MAGIC));
        assert!(!evict(&folder.bundle()).unwrap());
        drop(map);
        assert!(evict(&folder.bundle()).unwrap() && !is_cached(&file).unwrap());
        fs::read(folder.bundle()).unwrap();
        assert!(is_cached(&file).unwrap());
    }

    #[test]
    fn reading_a_large_tensor_stops_when_told() {
        let path = env::temp_dir().join(format!("verbatim-large-{}", process::id()));
        fs::write(&path, vec![7; 5 * PART + 3]).unwrap();
        let mut file = File::open(&path).unwrap();
        let asked = AtomicUsize::new(0);
        let range = 1..5 * PART + 3;
        let mut read = |most| {
            asked.store(0, std::sync::atomic::Ordering::Relaxed);
            let go_on = || asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < most;
            let found = read_digest(&mut file, &range, &go_on).unwrap();
            (found, asked.load(std::sync::atomic::Ordering::Relaxed))
        };
        assert_eq!(read(3), (None, 4));
        // 멈췄다가 다시 하면 처음부터 읽는다.
        assert_eq!(read(usize::MAX), (Some(digest(&vec![7; 5 * PART + 2], &mut Pool::new(1))), 6));
        fs::remove_file(&path).unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_part_the_storage_cannot_read_is_not_the_same() {
        // 연결하지 않은 주소를 읽으면 상한 저장 장치와 같은 오류가 난다.
        let mut broken = File::open("/proc/self/mem").unwrap();
        let error = read_digest(&mut broken, &(0..PART), &|| true).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EIO));
        assert_eq!(is_same(&mut broken, &(0..PART), 0, &|| true).unwrap(), Some(false));
        // 짧은 파일처럼 다른 까닭이면 정하지 않는다.
        assert!(is_same(&mut File::open("/dev/null").unwrap(), &(0..PART), 0, &|| true).is_err());
    }

    /// 표를 고치고 다시 봉인한다.
    fn reseal(good: &[u8], change: impl Fn(&mut [u8])) -> Vec<u8> {
        let mut bytes = good.to_vec();
        let table = word(&bytes[16..]) as usize;
        change(&mut bytes[table..]);
        let value = seal(&bytes[COVERED..START], &bytes[table..]);
        bytes[8..16].copy_from_slice(&value.to_le_bytes());
        bytes
    }

    fn unfit(folder: &Folder, bytes: &[u8]) -> Option<Unfit> {
        fs::write(folder.bundle(), bytes).unwrap();
        let gguf = Gguf::open(&folder.bundle()).and_then(|gguf| {
            gguf.check(&mut Pool::new(1))?;
            gguf.matrix(&mut Pool::new(1), 64, &[(16, "a".to_owned()), (16, "b".to_owned())])?;
            gguf.floats("norm", &[64])?;
            Ok(())
        });
        gguf.err().map(|e| *e.downcast_ref::<Unfit>().expect("the reason is told"))
    }

    /// 지워도 되는 것은 깨진 파일뿐이다. 이 앱이 읽지 못하는 새 형식의 파일을 깨진 것으로 보면 멀쩡한 모델이 지워진다.
    #[test]
    fn a_file_from_a_newer_version_is_not_damaged() {
        let folder = Folder::new();
        folder.make();
        let good = fs::read(folder.bundle()).unwrap();
        assert_eq!(unfit(&folder, &good), None);
        // 표의 첫 내용 "a b": 번호(4), 수(8), 이름(8 + 3) 다음에 형식이 있다.
        let format = 4 + 8 + 8 + 3;
        let new_format = reseal(&good, |table| {
            assert_eq!((&table[20..23], table[format]), (&b"a b"[..], 108));
            table[format] = 106;
        });
        assert_eq!(unfit(&folder, &new_format), Some(Unfit::Newer));
        assert_eq!(origin(&folder.bundle()), Some(ORIGIN));
        // 필요한 것이 없으면 만든 앱이 더 새로운지에 따라 다르다.
        let renamed = |table: &mut [u8]| table[20] = b'c';
        assert_eq!(unfit(&folder, &reseal(&good, renamed)), Some(Unfit::Outdated));
        let newer = reseal(&good, |table| {
            renamed(table);
            table[0] = 2;
        });
        assert_eq!(unfit(&folder, &newer), Some(Unfit::Newer));
        // 머리 부분을 다른 방법으로 담은 것도 깨진 것이 아니다.
        let headless = |table: &mut [u8]| {
            let at = table.windows(HEAD_NAME.len()).position(|name| name == HEAD_NAME.as_bytes()).unwrap();
            table[at] = b'G';
        };
        assert_eq!(unfit(&folder, &reseal(&good, headless)), Some(Unfit::Outdated));
        let newer = reseal(&good, |table| {
            headless(table);
            table[0] = 2;
        });
        assert_eq!(unfit(&folder, &newer), Some(Unfit::Newer));
        // 번호만 새롭고 필요한 것이 모두 있으면 연다.
        assert_eq!(unfit(&folder, &reseal(&good, |table| table[0] = 2)), None);
    }

    #[test]
    fn a_bundle_that_is_not_finished_leaves_nothing() {
        let folder = Folder::new();
        let gguf = Gguf::open(&folder.gguf()).unwrap().make_bundle(&folder.gguf(), &folder.bundle(), ORIGIN);
        let values = read(&gguf);
        assert!(unfinished(&folder.bundle()).exists());
        drop(gguf.unsaved());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
        assert_eq!(read(&gguf), values);
        // 만드는 사이에 모델을 지우면 만든 것도 남지 않는다.
        let gguf = Gguf::open(&folder.gguf()).unwrap().make_bundle(&folder.gguf(), &folder.bundle(), ORIGIN);
        read(&gguf);
        fs::rename(folder.gguf(), folder.0.join("moved")).unwrap();
        assert!(gguf.unsaved().unwrap().save().is_err());
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
        fs::rename(folder.0.join("moved"), folder.gguf()).unwrap();
        // 만들 수 없는 곳이면 메모리에 놓고 연다.
        let nowhere = folder.0.join("없는 폴더").join("model.bundle");
        let gguf = Gguf::open(&folder.gguf()).unwrap().make_bundle(&folder.gguf(), &nowhere, ORIGIN);
        assert_eq!(read(&gguf), values);
        assert!(gguf.unsaved().is_none());
    }
}
