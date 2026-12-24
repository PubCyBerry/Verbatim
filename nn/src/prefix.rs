//! 읽어 둔 지시문의 상태를 파일에 두고, 모델을 다시 열었을 때 그대로 올린다.
//!
//! 파일은 다시 놓은 가중치와 같은 폴더에 둔다. 정수는 모두 little endian이다.
//!
//! ```text
//!   0..8   "VERBSTAT"
//!   8..16  16바이트 뒤의 모든 내용에서 구한 값
//!  16..    형식의 번호(u32), 모델을 알아보는 글의 길이(u32)와 글, 토큰의 수(u32)와 토큰, 모델마다 다른 상태
//! ```
//!
//! 하나라도 다르면 파일을 쓰지 않고 지시문을 다시 읽는다.

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::{
    kernels::Pool,
    store::{digest, digest_part},
};

const MAGIC: &[u8; 8] = b"VERBSTAT";
const COVERED: usize = 16;
/// 상태의 모양이나 계산의 결과가 바뀌면 올린다.
const VERSION: u32 = 1;
/// 모델마다 남겨 두는 파일의 수. 말로 시킨 대로 고치는 지시문 둘(생각을 켠 것과 끈 것)과 언어마다 하나인 다듬는 지시문 셋이다. 이보다 적으면
/// 서로 지워 자꾸 다시 읽는다. 지시문이 바뀌면 가장 오래 쓰지 않은 것부터 지운다.
const KEPT: usize = 5;

/// 폴더와, 모델을 알아보는 글.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub dir: &'a Path,
    pub stamp: &'a str,
}

/// 저장한 상태. 모델이 쓴 순서대로 읽는다.
pub struct Saved<'a> {
    rest: &'a [u8],
}

impl Saved<'_> {
    /// 모자라면 `None`.
    pub fn halves(&mut self, out: &mut [u16]) -> Option<()> {
        let (bytes, rest) = self.rest.split_at_checked(size_of_val(out))?;
        out.iter_mut().zip(bytes.as_chunks().0).for_each(|(out, bytes)| *out = u16::from_le_bytes(*bytes));
        self.rest = rest;
        Some(())
    }

    pub fn floats(&mut self, out: &mut [f32]) -> Option<()> {
        let (bytes, rest) = self.rest.split_at_checked(size_of_val(out))?;
        out.iter_mut().zip(bytes.as_chunks().0).for_each(|(out, bytes)| *out = f32::from_le_bytes(*bytes));
        self.rest = rest;
        Some(())
    }

    /// 끝까지 읽었으면 `Some`.
    pub fn end(&self) -> Option<()> {
        self.rest.is_empty().then_some(())
    }
}

pub fn put_halves(out: &mut Vec<u8>, values: &[u16]) {
    let start = out.len();
    out.resize(start + size_of_val(values), 0);
    out[start..].as_chunks_mut().0.iter_mut().zip(values).for_each(|(out, value)| *out = value.to_le_bytes());
}

pub fn put_floats(out: &mut Vec<u8>, values: &[f32]) {
    let start = out.len();
    out.resize(start + size_of_val(values), 0);
    out[start..].as_chunks_mut().0.iter_mut().zip(values).for_each(|(out, value)| *out = value.to_le_bytes());
}

/// 상태 앞에 오는 내용.
fn head(stamp: &str, tokens: &[u32]) -> Vec<u8> {
    let mut head = VERSION.to_le_bytes().to_vec();
    head.extend((stamp.len() as u32).to_le_bytes());
    head.extend(stamp.as_bytes());
    head.extend((tokens.len() as u32).to_le_bytes());
    head.extend(tokens.iter().flat_map(|token| token.to_le_bytes()));
    head
}

fn path(dir: &Path, tokens: &[u32]) -> PathBuf {
    let bytes: Vec<u8> = tokens.iter().flat_map(|token| token.to_le_bytes()).collect();
    dir.join(format!("prefix-{:016x}.bin", digest_part(&bytes)))
}

fn is_prefix(path: &Path) -> bool {
    path.file_name().and_then(OsStr::to_str).is_some_and(|name| name.starts_with("prefix-") && name.ends_with(".bin"))
}

/// `tokens`를 읽은 상태의 파일이 있는지 여부. 쓸 수 있는 파일인지는 읽어 봐야 안다.
pub(crate) fn exists(place: Place, tokens: &[u32]) -> bool {
    path(place.dir, tokens).is_file()
}

/// `tokens`를 읽은 상태를 찾아 `load`에 넘긴다. 쓸 수 있는 파일이 없거나 `load`가 실패하면 false.
pub(crate) fn read(place: Place, tokens: &[u32], pool: &mut Pool, load: impl FnOnce(&mut Saved) -> Option<()>) -> bool {
    let path = path(place.dir, tokens);
    let Ok(bytes) = fs::read(&path) else { return false };
    let check = || {
        let (start, covered) = bytes.split_at_checked(COVERED)?;
        let rest = covered.strip_prefix(&head(place.stamp, tokens)[..])?;
        let same = start[..8] == *MAGIC && start[8..] == digest(covered, pool).to_le_bytes();
        load(&mut Saved { rest: same.then_some(rest)? })
    };
    let loaded = check().is_some();
    if loaded {
        // 오래 쓰지 않은 것부터 지우려고 쓴 시각을 남긴다.
        let _ = File::options().write(true).open(&path).and_then(|file| file.set_modified(SystemTime::now()));
    } else {
        let _ = fs::remove_file(&path);
    }
    loaded
}

/// `tokens`를 읽은 상태를 저장한다. 실패하면 다음에 지시문을 다시 읽을 뿐이므로 알리지 않는다.
pub(crate) fn write(place: Place, tokens: &[u32], pool: &mut Pool, save: impl FnOnce(&mut Vec<u8>)) {
    let mut bytes = [&[0; COVERED][..], &head(place.stamp, tokens)].concat();
    save(&mut bytes);
    let covered = digest(&bytes[COVERED..], pool);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..COVERED].copy_from_slice(&covered.to_le_bytes());
    let to = path(place.dir, tokens);
    let new = to.with_extension("new");
    let written =
        fs::create_dir_all(place.dir).and_then(|()| fs::write(&new, &bytes)).and_then(|()| fs::rename(&new, &to));
    if written.is_err() {
        let _ = fs::remove_file(&new);
        return;
    }
    let files = fs::read_dir(place.dir).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut others: Vec<_> = files
        .filter(|path| is_prefix(path) && *path != to)
        .map(|path| (path.metadata().and_then(|data| data.modified()).unwrap_or(SystemTime::UNIX_EPOCH), path))
        .collect();
    others.sort();
    for (_, path) in others.iter().rev().skip(KEPT - 1) {
        let _ = fs::remove_file(path);
    }
}

/// 이 모델에서 만든 상태의 파일인지 여부. 내용이 깨진 것은 알지 못한다.
pub(crate) fn is_current(path: &Path, stamp: &str) -> bool {
    let known = [&VERSION.to_le_bytes()[..], &(stamp.len() as u32).to_le_bytes(), stamp.as_bytes()].concat();
    let mut start = vec![0; COVERED + known.len()];
    let read = File::open(path).and_then(|mut file| file.read_exact(&mut start));
    is_prefix(path) && read.is_ok() && start.starts_with(MAGIC) && start[COVERED..] == known
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_is_found_only_for_the_same_model_and_tokens() {
        let dir = std::env::temp_dir().join(format!("verbatim-prefix-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut pool = Pool::new(2);
        let place = Place { dir: &dir, stamp: "model a" };
        let mut found = |place: Place, tokens: &[u32]| {
            let (mut halves, mut floats) = ([0; 2], [0.0; 1]);
            let load = |saved: &mut Saved| {
                saved.halves(&mut halves)?;
                saved.floats(&mut floats)?;
                saved.end()
            };
            read(place, tokens, &mut pool, load).then_some((halves, floats))
        };
        let put = |tokens: &[u32]| {
            write(place, tokens, &mut Pool::new(1), |out| {
                put_halves(out, &[7, 0xffff]);
                put_floats(out, &[-0.5]);
            });
        };
        assert_eq!(found(place, &[1, 2]), None);
        put(&[1, 2]);
        assert_eq!(found(place, &[1, 2]), Some(([7, 0xffff], [-0.5])));
        assert_eq!(found(place, &[1, 2, 3]), None);
        assert!(is_current(&path(&dir, &[1, 2]), "model a") && !is_current(&path(&dir, &[1, 2]), "model b"));
        // 다른 모델의 파일은 쓰지 않고 지운다.
        assert_eq!(found(Place { stamp: "model b", ..place }, &[1, 2]), None);
        assert_eq!(found(place, &[1, 2]), None);

        // 한 바이트라도 바뀌거나 잘리면 쓰지 않는다.
        put(&[1, 2]);
        let file = path(&dir, &[1, 2]);
        let whole = fs::read(&file).unwrap();
        for at in [0, 9, 17, whole.len() - 1] {
            let mut bytes = whole.clone();
            bytes[at] ^= 1;
            fs::write(&file, bytes).unwrap();
            assert_eq!(found(place, &[1, 2]), None, "byte {at}");
        }
        fs::write(&file, &whole[..whole.len() - 1]).unwrap();
        assert_eq!(found(place, &[1, 2]), None);

        for token in 0..6 {
            put(&[token]);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), KEPT);
        assert!(found(place, &[5]).is_some());
        fs::remove_dir_all(&dir).unwrap();
    }
}
