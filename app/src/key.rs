//! 설치마다 다른 [`Key`]를 앱 내부 저장소의 파일 하나에 둔다. 한 번만 쓴 낱말이나 한 번만 고친 짝의 해시에 섞는다.
//!
//! 새 휴대폰으로 옮기지 않는다(`app/android/res/xml/data_extraction.xml`). 열쇠가 바뀌면 앞의 해시는 쓸 수 없으므로, 해시를 저장하는 쪽은
//! 열쇠를 확인하는 값을 함께 두고 다르면 해시를 버린다.

use std::{fs, path::Path};

use verbatim_core::keyed::Key;

use crate::prefs::replace;

const FILE: &str = "habits.key";

/// 저장한 열쇠를 읽는다. 없거나 읽을 수 없으면 새로 정해 저장한다. 저장하지 못한 열쇠는 이 프로세스에서만 쓴다.
///
/// `dir`은 앱 내부 저장소의 `files` 폴더.
pub fn open(dir: &Path) -> Key {
    let path = dir.join(FILE);
    fs::read(&path).ok().and_then(|bytes| Key::from_bytes(&bytes)).unwrap_or_else(|| {
        let key = Key::fresh();
        // 실패하면 `replace`가 로그를 남긴다.
        let _ = replace(&path, key.bytes(), true);
        key
    })
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn the_key_stays_until_the_file_is_lost_or_broken() {
        let dir = tempdir().unwrap();
        let key = open(dir.path());
        assert_eq!(open(dir.path()), key);
        fs::write(dir.path().join(FILE), "short").unwrap();
        let next = open(dir.path());
        assert!(next != key && open(dir.path()) == next);
    }

    #[test]
    fn the_key_is_not_moved_to_a_new_phone() {
        let rules = include_str!("../android/res/xml/data_extraction.xml");
        let (_, moved) = rules.split_once("<device-transfer>").unwrap();
        assert!(moved.contains(&format!("path=\"{FILE}\"")));
    }
}
