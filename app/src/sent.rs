//! 다른 앱으로 보내는 파일의 복사본.
//!
//! 복사본은 이름을 알 수 없게 정한 폴더에 하나씩 둔다. 다른 앱이 준 주소에서는 그 폴더의 이름만 읽고, 이름의 모양이 맞지 않으면 찾지 않는다.
//! 그래서 어떤 주소로도 앱의 다른 파일을 열 수 없다.
//!
//! 앱 전용 외부 저장소에 둔다. 내부 저장소(`/data`)에 있는 파일이면 주소로 열 수 있어도 받지 않는 메신저가 있다. 다른 앱은 이 폴더를 스스로
//! 읽을 수 없지만, adb로는 읽을 수 있다.

use std::{
    fs::{self, File},
    hash::{BuildHasher, RandomState},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use verbatim_core::send::file_name;
use verbatim_engine::error;

/// 복사본을 두는 폴더. 외부 저장소의 것은 새 휴대폰으로 옮기지 않는다(data_extraction.xml).
const FOLDER: &str = "sending";

/// 복사본을 두는 가장 긴 시간. 받는 앱이 다 읽었는지 알 수 없어 시간으로 정한다.
pub const KEPT: Duration = Duration::from_secs(60 * 60);

/// 보낼 수 있게 만든 파일.
#[derive(Debug, PartialEq, Eq)]
pub struct Sent {
    /// 주소에 적는, 폴더의 이름.
    pub token: String,
    /// 받는 앱에 보이는 이름.
    pub name: String,
}

/// `from`의 앞 `most`바이트를 `name`이라는 이름의 파일로 복사한다.
pub fn put(external: &Path, name: &str, extension: &str, from: impl Read, most: u64) -> io::Result<Sent> {
    let sent = Sent { token: token(), name: format!("{}.{extension}", file_name(name)) };
    let folder = external.join(FOLDER).join(&sent.token);
    fs::create_dir_all(&folder)?;
    let copied = File::create_new(folder.join(&sent.name)).and_then(|mut to| {
        io::copy(&mut from.take(most), &mut to)?;
        to.flush()
    });
    copied.inspect_err(|_| drop(fs::remove_dir_all(&folder)))?;
    Ok(sent)
}

/// `token`이 가리키는 복사본.
pub fn find(external: &Path, token: &str) -> Option<PathBuf> {
    let known = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    if token.len() != 32 || !token.chars().all(known) {
        return None;
    }
    let mut entries = fs::read_dir(external.join(FOLDER).join(token)).ok()?;
    let entry = entries.next()?.ok()?;
    // 링크이면 따라가지 않는다.
    entry.file_type().ok()?.is_file().then(|| entry.path())
}

/// 파일의 형식.
pub fn kind(path: &Path) -> &'static str {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("txt") => "text/plain",
        Some("wav") => "audio/x-wav",
        _ => "application/octet-stream",
    }
}

/// `age`가 지난 복사본을 지운다. 받는 앱이 이미 열어 읽고 있으면 끝까지 읽힌다.
pub fn tidy(external: &Path, age: Duration) {
    let Ok(entries) = fs::read_dir(external.join(FOLDER)) else { return };
    for entry in entries.flatten() {
        let made = entry.metadata().and_then(|folder| folder.modified()).ok();
        // 시각을 알 수 없거나 앞날이면 언제까지나 남지 않게 지운다.
        if made.and_then(|made| made.elapsed().ok()).is_none_or(|past| past >= age)
            && let Err(e) = fs::remove_dir_all(entry.path())
        {
            error!("Verbatim", "could not remove a copy that was sent: {e}");
        }
    }
}

/// 복사본을 모두 지운다.
pub fn clear(external: &Path) {
    tidy(external, Duration::ZERO);
}

fn token() -> String {
    // 해시의 열쇠는 운영체제의 난수로 정해진다.
    let part = || RandomState::new().hash_one(0_u8);
    format!("{:016x}{:016x}", part(), part())
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn a_copy_is_found_only_by_its_own_address() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("settings.json"), "secret").unwrap();
        let first = put(dir.path(), "회의/록", "txt", &b"hello, world"[..], 5).unwrap();
        let second = put(dir.path(), "", "wav", &b"sound"[..], u64::MAX).unwrap();
        assert!(first.token != second.token && first.name == "회의 록.txt" && second.name == "기록.wav");
        let path = find(dir.path(), &first.token).unwrap();
        assert_eq!((fs::read(&path).unwrap(), kind(&path)), (b"hello".to_vec(), "text/plain"));
        let escapes = ["", ".", "..", "../settings.json", "..%2fsettings.json", &"0".repeat(32), &first.token[1..]];
        for token in escapes.iter().copied().chain([&*first.token.to_uppercase(), &format!("{}/..", first.token)]) {
            let found = find(dir.path(), token);
            assert!(found.is_none() || token == first.token, "{token}: {found:?}");
        }
    }

    #[test]
    fn a_copy_goes_away_when_its_time_is_over() {
        let dir = tempdir().unwrap();
        clear(dir.path());
        let sent = put(dir.path(), "글", "txt", &b"a"[..], 1).unwrap();
        tidy(dir.path(), KEPT);
        assert!(find(dir.path(), &sent.token).is_some());
        clear(dir.path());
        assert!(find(dir.path(), &sent.token).is_none());
    }

    #[test]
    fn a_copy_that_failed_leaves_nothing() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("gone"))
            }
        }
        let dir = tempdir().unwrap();
        assert!(put(dir.path(), "글", "txt", Broken, 1).is_err());
        assert_eq!(fs::read_dir(dir.path().join(FOLDER)).unwrap().count(), 0);
    }
}
