//! 점수를 먼저 어림하는 행렬([`Shortlist`])을 파일에 두고 mmap으로 읽는다.
//!
//! 모델 파일에 있는 8비트 행렬에서 만들므로 모델을 다시 받지 않아도 되고, 지워도 다음에 열 때 다시 만든다. 읽어 둔 지시문의 상태와 같은
//! 폴더에 둔다. 정수는 모두 little endian이다.
//!
//! ```text
//!   0..8   "VERBROUG"
//!   8..16  16바이트 뒤의 모든 내용에서 구한 값
//!  16..    판의 번호(u32), 모델을 알아보는 글의 길이(u32)와 글, 출력과 입력의 크기(u64), 64바이트까지 0
//!          행마다 버린 값의 크기(f32), 64바이트까지 0
//!          4비트로 줄인 행렬
//! ```

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use memmap2::Mmap;

use crate::{
    kernels::{Matrix, Packing, Pool, Shortlist},
    prefix::Place,
    store::{Digester, digest},
};

const MAGIC: &[u8; 8] = b"VERBROUG";
const COVERED: usize = 16;
const ALIGN: usize = 64;
/// 4비트로 줄이는 방법이나 버린 값의 크기를 구하는 방법이 바뀌면 올린다.
const VERSION: u32 = 1;

/// 저장해 둔 것을 읽고, 없으면 만들어 저장한다. `makes`가 거짓이거나 저장하지 못하면 `None`이다. 저장하지 않고 메모리에 두면 메모리를
/// 아끼려는 뜻이 없어진다.
pub(crate) fn open(place: Place, pool: &mut Pool, exact: &Matrix, makes: bool) -> Option<(Arc<Mmap>, Shortlist)> {
    let path = path(place.dir);
    let head = head(place.stamp, exact);
    if let Some(found) = read(&path, &head, pool, exact) {
        return Some(found);
    }
    // 쓸 수 없는 파일이 저장 공간을 차지하지 않게 한다.
    let _ = fs::remove_file(&path);
    if !makes {
        return None;
    }
    let new = path.with_extension("new");
    let list = Shortlist::new(pool, exact);
    let written = fs::create_dir_all(place.dir).and_then(|()| write(&new, &head, &list));
    if written.and_then(|()| fs::rename(&new, &path)).is_err() {
        let _ = fs::remove_file(&new);
        return None;
    }
    drop(list);
    read(&path, &head, pool, exact)
}

/// 이 모델에서 만든 파일인지 여부. 내용이 깨진 것은 알지 못한다.
pub(crate) fn is_current(file: &Path, stamp: &str) -> bool {
    let known = start(stamp);
    let mut bytes = vec![0; COVERED + known.len()];
    let read = File::open(file).and_then(|mut file| file.read_exact(&mut bytes));
    file.file_name() == path(Path::new("")).file_name()
        && read.is_ok()
        && bytes.starts_with(MAGIC)
        && bytes[COVERED..] == known
}

fn path(dir: &Path) -> PathBuf {
    dir.join("rough.bin")
}

fn start(stamp: &str) -> Vec<u8> {
    [&VERSION.to_le_bytes()[..], &(stamp.len() as u32).to_le_bytes(), stamp.as_bytes()].concat()
}

/// 배열 앞에 오는 내용. 배열이 64바이트로 정렬되게 끝난다.
fn head(stamp: &str, exact: &Matrix) -> Vec<u8> {
    let mut head = start(stamp);
    [exact.rows(), exact.cols()].iter().for_each(|size| head.extend((*size as u64).to_le_bytes()));
    head.resize((COVERED + head.len()).next_multiple_of(ALIGN) - COVERED, 0);
    head
}

fn read(path: &Path, head: &[u8], pool: &mut Pool, exact: &Matrix) -> Option<(Arc<Mmap>, Shortlist)> {
    let file = File::open(path).ok()?;
    // SAFETY: 이 파일은 고치지 않고 새 파일로 바꾼다. 바꾸거나 지워도 연결한 내용은 남는다.
    let map = Arc::new(unsafe { Mmap::map(&file) }.ok()?);
    let (rows, cols) = (exact.rows(), exact.cols());
    let errors = COVERED + head.len();
    let matrix = (errors + rows * size_of::<f32>()).next_multiple_of(ALIGN);
    if map.len() != matrix + Packing::S4.size(rows, cols) || !map[COVERED..].starts_with(head) {
        return None;
    }
    if map[..8] != *MAGIC || map[8..COVERED] != digest(&map[COVERED..], pool).to_le_bytes() {
        return None;
    }
    let errors = map[errors..][..rows * size_of::<f32>()].as_chunks().0.iter().copied().map(f32::from_le_bytes);
    let errors = errors.collect();
    let rough = Matrix::from_bytes(Packing::S4, rows, cols, map.clone(), matrix).ok()?;
    Some((map, Shortlist::from_parts(rough, errors)))
}

fn write(path: &Path, head: &[u8], list: &Shortlist) -> io::Result<()> {
    let mut errors: Vec<u8> = list.errors().iter().flat_map(|error| error.to_le_bytes()).collect();
    errors.resize(errors.len().next_multiple_of(ALIGN), 0);
    let mut digester = Digester::default();
    let parts = [head, &errors, list.rough().bytes()];
    parts.iter().for_each(|part| digester.add(part));
    let mut file = File::create(path)?;
    file.write_all(MAGIC)?;
    file.write_all(&digester.finish().to_le_bytes())?;
    parts.iter().try_for_each(|part| file.write_all(part))?;
    // 이름을 바꾼 뒤에 전원이 꺼져도 내용이 빈 파일이 남지 않게 한다.
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernels::Source;

    #[test]
    fn a_file_is_made_once_and_made_again_when_it_cannot_be_used() {
        let dir = std::env::temp_dir().join(format!("verbatim-rough-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut pool = Pool::new(2);
        let weights: Vec<f32> = (0..20 * 64).map(|i| (i as f32 * 0.7).sin()).collect();
        let exact = Matrix::pack(&mut pool, 64, &[(20, Source::F32(&weights))]).unwrap();
        let expected = Shortlist::new(&mut pool, &exact);
        let mut open = |stamp: &str, makes: bool| {
            let opened = open(Place { dir: &dir, stamp }, &mut pool, &exact, makes);
            let same = |list: &Shortlist| {
                list.errors() == expected.errors() && list.rough().bytes() == expected.rough().bytes()
            };
            opened.map(|(_, list)| assert!(same(&list))).is_some()
        };
        let file = path(&dir);
        assert!(!open("a", false) && !file.exists());
        assert!(open("a", true) && open("a", false));
        assert!(is_current(&file, "a") && !is_current(&file, "b") && !is_current(&dir.join("a.bin"), "a"));

        // 내용이 깨졌거나, 잘렸거나, 다른 모델의 것이면 지우고 다시 만든다.
        let good = fs::read(&file).unwrap();
        let mut damaged = good.clone();
        *damaged.last_mut().unwrap() ^= 1;
        for bytes in [&damaged[..], &good[..good.len() - 1], &good[..10], &[]] {
            fs::write(&file, bytes).unwrap();
            assert!(!open("a", false) && !file.exists());
            fs::write(&file, bytes).unwrap();
            assert!(open("a", true) && fs::read(&file).unwrap() == good);
        }
        assert!(open("b", true) && is_current(&file, "b"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
