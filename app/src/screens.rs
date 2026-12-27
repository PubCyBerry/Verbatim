//! 앱을 열 때 WebView 없이 그리는 화면(`screen/`)과 WebView의 화면(`ui/`) 가운데 무엇을 쓸지 정한다.
//!
//! 제어부가 설정을 읽기 전에 알아야 하므로 설정과 따로 앱 내부 저장소의 파일 둘에 적는다. 고른 적이 없으면 `screen/`을 쓴다.
//!
//! | `new-screen` | `old-screen` | 쓰는 화면 |
//! |---|---|---|
//! | 있음 | - | `screen/` |
//! | 없음 | 없음 | `screen/` |
//! | 없음 | 있음 | `ui/` |
//!
//! `new-screen`만 쓰던 앱은 이것이 있을 때만 `screen/`을 썼다. 그런 앱에서 끈 것은 고른 적이 없는 것과 구별되지 않는다.

use std::{
    fs::{self, File},
    io,
    path::Path,
};

/// 내용은 `screen/`을 열다가 끝난 횟수다. 열 때마다 하나를 더하고, 열린 것을 확인하면 비운다.
const NEW: &str = "new-screen";
const OLD: &str = "old-screen";

/// `screen/`을 이만큼 이어서 열지 못하면 `ui/`로 바꾼다. 바꾸지 않으면 앱의 데이터를 지워야 앱을 쓸 수 있다.
const MOST_FAILURES: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    New,
    Old,
    /// 이어서 열지 못해 `ui/`로 바꿨다.
    GaveUp,
}

/// 다음에 앱을 열 때 `screen/`을 쓰는지 여부.
pub fn wanted(files: &Path) -> bool {
    files.join(NEW).exists() || !files.join(OLD).exists()
}

/// 앱을 열기 시작한다. 여는 중임을 적지 못하면 오류이고, 그때는 `ui/`를 열어야 한다. 적지 않고 `screen/`을 열면 열지 못해도 횟수가 늘지
/// 않아 끝없이 되풀이한다.
pub fn open(files: &Path) -> io::Result<Opening> {
    if !wanted(files) {
        return Ok(Opening::Old);
    }
    let path = files.join(NEW);
    let failures = fs::read_to_string(&path).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0);
    if failures < MOST_FAILURES {
        fs::write(&path, (failures + 1).to_string())?;
        return Ok(Opening::New);
    }
    choose(files, false)?;
    Ok(Opening::GaveUp)
}

/// `screen/`이 제대로 열렸다.
pub fn opened(files: &Path) -> io::Result<()> {
    // 그사이에 `ui/`를 골랐으면 파일이 없다. 다시 만들면 고른 것이 없던 일이 된다.
    match File::options().write(true).truncate(true).open(files.join(NEW)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result.map(drop),
    }
}

/// 다음에 앱을 열 때부터 `screen/`을 쓸지 정한다.
pub fn choose(files: &Path, on: bool) -> io::Result<()> {
    let (new, old) = (files.join(NEW), files.join(OLD));
    if !on {
        fs::write(old, [])?;
        return remove(&new);
    }
    // 이미 쓰고 있으면 열지 못한 횟수를 지우지 않는다.
    if !new.exists() {
        fs::write(new, [])?;
    }
    remove(&old)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn the_new_screen_opens_unless_the_old_one_was_chosen() {
        let dir = tempdir().unwrap();
        let files = dir.path();
        // 새로 설치했거나, 고른 적이 없는 앱을 업데이트했다.
        assert!(wanted(files) && open(files).unwrap() == Opening::New);
        opened(files).unwrap();
        for _ in 0..3 {
            choose(files, false).unwrap();
            assert!(!wanted(files));
            for _ in 0..3 {
                assert_eq!(open(files).unwrap(), Opening::Old);
                opened(files).unwrap();
            }
            choose(files, true).unwrap();
            assert!(wanted(files) && open(files).unwrap() == Opening::New);
            opened(files).unwrap();
        }
    }

    #[test]
    fn an_app_that_was_already_using_the_new_screen_goes_on() {
        for before in ["", "1"] {
            let dir = tempdir().unwrap();
            fs::write(dir.path().join(NEW), before).unwrap();
            assert_eq!(open(dir.path()).unwrap(), Opening::New);
        }
    }

    /// 앞의 앱으로 돌아가 다시 켰으면 `old-screen`이 남아 있어도 켠 것이다.
    #[test]
    fn what_an_older_app_turned_on_stays_on() {
        let dir = tempdir().unwrap();
        choose(dir.path(), false).unwrap();
        fs::write(dir.path().join(NEW), []).unwrap();
        assert!(wanted(dir.path()));
    }

    #[test]
    fn it_gives_up_after_failing_twice_and_does_not_try_again() {
        let dir = tempdir().unwrap();
        let files = dir.path();
        let opens = |count| (0..count).map(|_| open(files).unwrap()).collect::<Vec<_>>();
        use Opening::*;
        assert_eq!(opens(6), [New, New, GaveUp, Old, Old, Old]);
        // 다시 켜면 처음부터 센다.
        choose(files, true).unwrap();
        assert_eq!(opens(5), [New, New, GaveUp, Old, Old]);
        // 한 번 열리면 앞의 실패를 잊는다.
        choose(files, true).unwrap();
        assert_eq!(opens(1), [New]);
        opened(files).unwrap();
        assert_eq!(opens(4), [New, New, GaveUp, Old]);
        // 이미 켜져 있을 때 다시 켜도 실패한 횟수는 그대로다.
        choose(files, true).unwrap();
        assert_eq!(opens(1), [New]);
        choose(files, true).unwrap();
        assert_eq!(opens(3), [New, GaveUp, Old]);
    }

    /// 저장 공간이 없는 때처럼 적을 수 없으면 새 화면을 열지 않는다.
    #[test]
    fn it_does_not_open_the_new_screen_when_it_cannot_be_counted() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(NEW)).unwrap();
        assert!(open(dir.path()).is_err());
        // 포기한 것을 적지 못해도 새 화면을 다시 열지 않는다.
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(NEW), "2").unwrap();
        fs::create_dir(dir.path().join(OLD)).unwrap();
        for _ in 0..3 {
            assert!(open(dir.path()).is_err());
        }
    }
}
