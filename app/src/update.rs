//! 앱의 새 버전을 찾아 받고, 믿을 수 있는 파일일 때만 시스템에 설치를 맡긴다.
//!
//! 사용자가 시킨 것은 controller/update.rs가, 저절로 하는 것은 [`by_itself`]가 한다. 저절로 할 때는 시스템이 이 일만 하려고 프로세스를 켰을 수
//! 있으므로 제어부를 만들지 않는다. 만들면 음성 모델까지 연다.

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use verbatim_core::{
    download::{Failure, Get, Reason, Request, Result, Watch, fetch_patiently},
    inflate::sha256,
    say,
    update::{LATEST, Release, Trouble, Version},
};
use verbatim_engine::{error, info};

use crate::{CONTROLLER, VERSION, platform, prefs};

/// 받을 파일의 주소는 이것으로 시작해야 한다.
const FILES: &str = "https://github.com/PubCyBerry/Verbatim/releases/download/";

/// 받을 파일의 크기로 믿을 수 있는 한도. 지금 파일의 열 배쯤이다.
const LARGEST: u64 = 300_000_000;

/// 답의 크기로 믿을 수 있는 한도.
const LONGEST_ANSWER: u64 = 1 << 20;

/// 설치를 맡기고 답을 기다리는 시간. 시스템이나 Play Protect가 사용자에게 묻는 창을 띄우고 답을 기다리면 끝없이 멈춰 있을 수 있다.
const PATIENCE: Duration = Duration::from_secs(180);

/// 업데이트하는 쪽이 갖는 것. 사용자가 시킨 것과 저절로 하는 것이 같은 파일을 함께 쓰지 않게 한다.
pub struct Turn(());

static TAKEN: AtomicBool = AtomicBool::new(false);

/// 저절로 하던 것을 멈추라고 했는지 여부. 시스템이 멈추라고 하거나, 사용자가 직접 시켰을 때다.
pub static STOPPED: AtomicBool = AtomicBool::new(false);

impl Turn {
    /// 사용자가 시켰다. 저절로 하던 것이 있으면 멈추고 그 자리를 넘겨받는다. 바로 멈추지 않으면 `None`이다.
    pub fn take_over() -> Option<Self> {
        const TRIES: u32 = 50;
        (0..TRIES).find_map(|i| {
            if i > 0 {
                STOPPED.store(true, Ordering::Relaxed);
                thread::sleep(Duration::from_millis(100));
            }
            Self::take()
        })
    }

    pub fn take() -> Option<Self> {
        (!TAKEN.swap(true, Ordering::SeqCst)).then_some(Self(()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        TAKEN.store(false, Ordering::SeqCst);
    }
}

fn folder(files: &Path) -> PathBuf {
    files.join("update")
}

/// [`LATEST`]의 답을 읽는다. 아는 모양과 조금이라도 다르면 `None`이다.
///
/// 릴리스를 만들고 APK를 올리기까지 몇 분이 걸린다. 그동안에는 받을 것이 아직 없다.
fn read(answer: &[u8]) -> Option<Option<Release>> {
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        size: u64,
        digest: Option<String>,
        browser_download_url: String,
    }
    let answer: Answer = serde_json::from_slice(answer).ok()?;
    let version: Version = answer.tag_name.strip_prefix('v')?.parse().ok()?;
    let name = format!("verbatim-{version}-release.apk");
    let Some(asset) = answer.assets.into_iter().find(|asset| asset.name == name) else { return Some(None) };
    let sha256 = asset.digest?.strip_prefix("sha256:")?.to_ascii_lowercase();
    let hex = sha256.len() == 64 && sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
    let url = asset.browser_download_url;
    let known = url == format!("{FILES}v{version}/{name}") && (1..=LARGEST).contains(&asset.size);
    (hex && known).then_some(Some(Release { version, url, bytes: asset.size, sha256 }))
}

/// `mine`보다 새로 공개한 버전. 없으면 `None`.
pub fn find(get: Get, mine: &str, free_only: bool) -> Result<Option<Release>> {
    let answer = get(&Request { url: LATEST, range: None, free_only })?;
    if answer.status != 200 {
        return Err(Failure::new(Reason::Server, format!("HTTP {}", answer.status)).into());
    }
    let mut text = Vec::new();
    answer.body.take(LONGEST_ANSWER).read_to_end(&mut text)?;
    let release = read(&text).ok_or("the answer is not one this app knows")?;
    let mine: Version = mine.parse().map_err(|()| "this app has no proper version")?;
    Ok(release.filter(|release| release.version > mine))
}

/// `release`의 파일을 받아 알려 준 것과 같은지 확인한다. 이미 받아 둔 것이면 다시 받지 않는다.
pub fn receive(get: Get, files: &Path, release: &Release, watch: &Watch) -> Result<PathBuf> {
    let folder = folder(files);
    fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{}.apk", release.version));
    let part = folder.join(format!("{}.part", release.version));
    let note = note(&folder, release.version);
    // 다른 버전을 받다 만 것은 이제 쓸 곳이 없다.
    for entry in fs::read_dir(&folder)?.flatten().filter(|entry| ![&path, &part, &note].contains(&&entry.path())) {
        _ = fs::remove_file(entry.path());
    }
    let same = |path: &Path| -> Result<bool> {
        watch.verifying(release.bytes);
        Ok(sha256(File::open(path)?, || watch.keep_going())? == release.sha256)
    };
    if path.exists() && same(&path)? {
        remember(&folder, release, false)?;
        return Ok(path);
    }
    fetch_patiently(get, &release.url, 0, release.bytes, &part, watch)?;
    if !same(&part)? {
        fs::remove_file(&part)?;
        return Err(Failure::new(Reason::Damaged, "the file is not the one that was announced").into());
    }
    fs::rename(&part, &path)?;
    remember(&folder, release, false)?;
    Ok(path)
}

/// 받아 둔 새 버전. 앱을 다시 켜도 설치할 수 있게 파일의 옆에 적는다.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prepared {
    pub release: Release,
    /// 저절로 설치하려 했지만 사용자가 답해야 했는지 여부. 날마다 묻지 않도록, 이 버전은 사용자가 누를 때만 설치한다.
    pub asks: bool,
}

fn note(folder: &Path, version: Version) -> PathBuf {
    folder.join(format!("{version}.json"))
}

/// 이미 `asks`로 적어 둔 것은 그대로 둔다.
fn remember(folder: &Path, release: &Release, asks: bool) -> Result<()> {
    let path = note(folder, release.version);
    let known = fs::read(&path).ok().and_then(|text| serde_json::from_slice::<Prepared>(&text).ok());
    let asks = asks || known.is_some_and(|known| known.asks && known.release == *release);
    Ok(fs::write(path, serde_json::to_vec(&Prepared { release: release.clone(), asks })?)?)
}

/// 받아 두었고 `mine`보다 새로운 버전. 파일이 맞는지는 설치할 때 다시 확인한다.
pub fn prepared(files: &Path, mine: &str) -> Option<Prepared> {
    let (folder, mine) = (folder(files), mine.parse::<Version>().ok()?);
    let notes = fs::read_dir(&folder).ok()?.flatten().map(|entry| entry.path());
    let notes = notes.filter(|path| path.extension().is_some_and(|kind| kind == "json"));
    let read = |path: PathBuf| serde_json::from_slice::<Prepared>(&fs::read(path).ok()?).ok();
    let ready =
        |kept: &Prepared| kept.release.version > mine && folder.join(format!("{}.apk", kept.release.version)).exists();
    notes.filter_map(read).filter(ready).max_by_key(|kept| kept.release.version)
}

/// 맡긴 설치에 시스템이 준 답. 설치됐으면 프로세스가 끝나므로 여기에 없다.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// 사용자에게 물어야 하는데 지금은 물을 수 없다.
    Asks,
    /// 사용자가 설치하지 않기로 했다.
    Canceled,
    Failed,
}

/// 마지막으로 맡긴 설치의 번호와 그 답.
static HANDED: Mutex<(i32, Option<Reply>)> = Mutex::new((0, None));
static ANSWERED: Condvar = Condvar::new();

/// `session`에 설치를 맡긴다. 답이 먼저 올 수 있으므로 맡기기 전에 부른다.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn hand_over(session: i32) {
    *HANDED.lock().unwrap() = (session, None);
    ANSWERED.notify_all();
}

/// 시스템의 답이 왔다. 버린 설치의 답은 읽지 않는다.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn answer(session: i32, reply: Reply) {
    let mut handed = HANDED.lock().unwrap();
    if handed.0 == session {
        handed.1 = Some(reply);
        ANSWERED.notify_all();
    }
}

/// 맡긴 설치가 끝난 모습.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Failed(Trouble),
    /// 사용자가 설치하지 않기로 했다.
    Canceled,
    /// 사용자가 답해야 하거나 답이 오지 않아 그만두었다. 받은 파일은 그대로 있다.
    Waits,
    /// 옮기는 사이에 앱을 쓰기 시작해 맡기지 않았다.
    InUse,
    /// 그사이에 새로 맡겼다. 결과는 그쪽이 본다.
    Replaced,
}

/// `session`의 답을 `patience`까지 기다린다.
fn wait_for(session: i32, patience: Duration) -> Ended {
    let until = Instant::now() + patience;
    let mut handed = HANDED.lock().unwrap();
    loop {
        match *handed {
            (now, _) if now != session => return Ended::Replaced,
            (_, Some(Reply::Canceled)) => return Ended::Canceled,
            (_, Some(Reply::Failed)) => return Ended::Failed(Trouble::Install),
            (_, Some(Reply::Asks)) => return Ended::Waits,
            (_, None) => {}
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ended::Waits;
        }
        handed = ANSWERED.wait_timeout(handed, left).unwrap().0;
    }
}

/// 받은 파일이 이 앱의 새 버전인지 보고 설치를 맡긴 뒤, 끝날 때까지 지켜본다. 설치되면 프로세스가 끝나 돌아오지 않는다.
///
/// 기다리는 동안 사용자가 다시 누를 수 있도록 `turn`은 맡기자마자 놓는다. 파일을 시스템에 옮기는 데 몇 초가 걸리므로, 지금 프로세스가 끝나도
/// 되는지(`in_use`)는 다 옮긴 뒤 맡기기 바로 전에 본다.
pub fn install(turn: Turn, path: &Path, release: &Release, by_user: bool, in_use: &dyn Fn() -> bool) -> Ended {
    let session = match hand_to_system(path, release, by_user, in_use) {
        Ok(Some(session)) => session,
        Ok(None) => return Ended::InUse,
        Err(trouble) => return Ended::Failed(trouble),
    };
    drop(turn);
    let ended = wait_for(session, PATIENCE);
    if ended == Ended::Waits {
        info!("Verbatim", "update: the installation waits for the user");
        // 답하지 않은 창이 나중에 눌려 갑자기 설치되지 않게 한다.
        platform::abandon(session);
    }
    ended
}

fn hand_to_system(
    path: &Path,
    release: &Release,
    by_user: bool,
    in_use: &dyn Fn() -> bool,
) -> std::result::Result<Option<i32>, Trouble> {
    let packages = platform::inspect(path).and_then(|new| Ok((new, platform::installed()?)));
    let (new, mine) = packages.map_err(|e| {
        error!("Verbatim", "update: the file cannot be read: {e}");
        Trouble::Refused
    })?;
    if let Err(why) = new.replaces(&mine, release) {
        error!("Verbatim", "update: refused, {why}");
        _ = fs::remove_file(path);
        return Err(Trouble::Refused);
    }
    platform::install(path, release, by_user, in_use).map_err(|e| {
        error!("Verbatim", "update: {e}");
        Trouble::Install
    })
}

/// 설치했거나 쓸모없어진 파일을 지운다. 받고 있으면 그대로 둔다.
pub fn tidy(files: &Path, mine: &str) {
    let Some(_turn) = Turn::take() else { return };
    let Ok(mine) = mine.parse::<Version>() else { return };
    let newer = |path: &Path| {
        let version = path.file_stem().and_then(|name| name.to_str()).and_then(|name| name.parse::<Version>().ok());
        version.is_some_and(|version| version > mine)
    };
    for entry in fs::read_dir(folder(files)).into_iter().flatten().flatten() {
        if !newer(&entry.path()) {
            _ = fs::remove_file(entry.path());
        }
    }
}

/// 사용자가 앱이나 음성 키보드를 쓰고 있거나 화면을 보고 있는지 여부. 설치하면 프로세스가 끝나므로 그동안에는 하지 않는다.
///
/// 화자를 저절로 다시 나누는 동안에도 하지 않는다. 나누다가 앱이 세 번 끝나면 그 기록은 더 나누지 않는다.
fn in_use() -> bool {
    platform::is_awake()
        || CONTROLLER
            .get()
            .is_some_and(|controller| controller.in_use() || controller.view.read(|s| s.redividing.is_some()))
}

/// 하루에 한 번 시스템이 부른다. 새 버전이 있으면 Wi-Fi로 받아 설치한다. `cancel`이 참이 되면 그만두고, 받은 것은 남겨 다음에 이어 받는다.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn by_itself(cancel: &AtomicBool) {
    let files = platform::dirs().files;
    if !prefs::saved_settings(&files).updates || in_use() {
        return;
    }
    let Some(turn) = Turn::take() else { return };
    let watch = Watch { cancel, report: &|_| {}, metered: Some(&platform::is_metered) };
    let received = find(platform::get, VERSION, true).and_then(|release| {
        let waits = |release: &Release| {
            prepared(&files, VERSION).is_some_and(|kept| kept.asks && kept.release.version >= release.version)
        };
        let Some(release) = release.filter(|release| !waits(release)) else { return Ok(None) };
        let path = receive(platform::get, &files, &release, &watch)?;
        Ok(Some((path, release)))
    });
    let (path, release) = match received {
        Ok(Some(received)) => received,
        Ok(None) => return info!("Verbatim", "update: nothing to do"),
        Err(e) => return error!("Verbatim", "update: {e}"),
    };
    // 그사이에 쓰기 시작했으면 다음에 설치한다.
    let stops = || cancel.load(Ordering::Relaxed) || in_use();
    if !stops() && install(turn, &path, &release, false, &stops) == Ended::Waits {
        if let Err(e) = remember(&folder(&files), &release, true) {
            error!("Verbatim", "update: {e}");
        }
        platform::follow_locale();
        platform::tell_received(&say::settings::update_prepared(&release.version.to_string()));
    }
    if let Some(controller) = CONTROLLER.get() {
        controller.show_prepared();
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, io::Cursor};

    use tempfile::tempdir;
    use verbatim_core::{download::Answer, state::Transfer};

    use super::{answer as answer_to, *};

    const APK: &[u8] = b"not really an app";

    fn release(version: &str, content: &[u8]) -> Release {
        let sha256 = sha256(content, || Ok(())).unwrap();
        Release { version: version.parse().unwrap(), url: "apk".to_owned(), bytes: content.len() as u64, sha256 }
    }

    fn answer(status: u16, body: impl Into<Vec<u8>>) -> Answer {
        Answer { status, whole: None, body: Box::new(Cursor::new(body.into())) }
    }

    fn latest(_: &Request) -> Result<Answer> {
        let (base, hash) = ("https://github.com/PubCyBerry/Verbatim/releases/download/v1.2.0", "a".repeat(64));
        Ok(answer(
            200,
            format!(
                r#"{{"tag_name":"v1.2.0","assets":[{{"name":"verbatim-1.2.0-release.apk","size":9,
                "digest":"sha256:{hash}","browser_download_url":"{base}/verbatim-1.2.0-release.apk"}}]}}"#
            ),
        ))
    }

    /// 다른 시험이 [`Turn`]을 갖고 있는 동안에는 [`tidy`]가 아무것도 하지 않는다.
    fn tidy_until(done: impl Fn() -> bool, files: &Path, mine: &str) {
        while !done() {
            tidy(files, mine);
            std::thread::yield_now();
        }
    }

    const HASH: &str = "591a2101e8b49fb440c3acbf96cd8a9bd5d0382507eb88ab6899b7a1385ce994";

    fn whole_answer() -> String {
        format!(
            r#"{{"tag_name":"v0.23.0","name":"v0.23.0","assets":[
            {{"name":"verbatim-0.23.0-windows-x64.zip","size":6550370,"digest":"sha256:852d",
              "browser_download_url":"{FILES}v0.23.0/verbatim-0.23.0-windows-x64.zip"}},
            {{"name":"verbatim-0.23.0-release.apk","size":19465468,"digest":"sha256:{HASH}",
              "browser_download_url":"{FILES}v0.23.0/verbatim-0.23.0-release.apk"}}]}}"#
        )
    }

    #[test]
    fn the_answer_names_the_file_for_this_phone() {
        let url = format!("{FILES}v0.23.0/verbatim-0.23.0-release.apk");
        let expected = Release { version: "0.23.0".parse().unwrap(), url, bytes: 19_465_468, sha256: HASH.to_owned() };
        assert_eq!(read(whole_answer().as_bytes()), Some(Some(expected)));
        // 아직 APK를 올리지 않았다.
        assert_eq!(read(whole_answer().replace("-release.apk\",", ".zip\",").as_bytes()), Some(None));
    }

    #[test]
    fn an_answer_that_is_not_whole_is_not_used() {
        for (from, to) in [
            (HASH, "591a"),
            (HASH, &"z".repeat(64)),
            ("sha256:591", "sha512:591"),
            (r#""digest":"sha256:591"#, r#""other":"sha256:591"#),
            ("v0.23.0/verbatim-0.23.0-release", "v0.22.0/verbatim-0.23.0-release"),
            ("https://github.com/PubCyBerry/Verbatim/", "https://github.com/Someone/Verbatim/"),
            ("https://github.com", "http://github.com"),
            ("19465468", "0"),
            ("19465468", "3000000000"),
            (r#""tag_name":"v0.23.0""#, r#""tag_name":"latest""#),
            ("]}", ""),
        ] {
            let changed = whole_answer().replace(from, to);
            assert_ne!(changed, whole_answer(), "{from}");
            assert_eq!(read(changed.as_bytes()), None, "{from} -> {to}");
        }
    }

    #[test]
    fn only_a_newer_release_is_found() {
        assert_eq!(find(latest, "1.1.9", false).unwrap().unwrap().version.to_string(), "1.2.0");
        for same_or_newer in ["1.2.0", "1.2.1", "2.0.0"] {
            assert_eq!(find(latest, same_or_newer, false).unwrap(), None);
        }
        assert!(find(|_| Ok(answer(403, "{}")), "1.0.0", false).is_err());
        assert!(find(|_| Ok(answer(200, "<html>")), "1.0.0", false).is_err());
    }

    #[test]
    fn a_file_is_kept_only_when_it_is_the_announced_one() {
        let (dir, cancel) = (tempdir().unwrap(), AtomicBool::new(false));
        let steps = RefCell::new(Vec::new());
        let report = |transfer: Transfer| steps.borrow_mut().push(transfer.verifying);
        let watch = Watch { cancel: &cancel, report: &report, metered: None };
        let get: Get = |_| Ok(answer(200, APK));
        // 크기가 같고 내용이 다르다.
        let other = release("1.2.0", b"not really an apt");
        let failed = receive(get, dir.path(), &other, &watch).unwrap_err();
        assert_eq!(Reason::of(&*failed), Reason::Damaged);
        assert_eq!(fs::read_dir(folder(dir.path())).unwrap().count(), 0);

        let good = release("1.2.0", APK);
        let path = receive(get, dir.path(), &good, &watch).unwrap();
        assert_eq!(fs::read(&path).unwrap(), APK);
        assert!(steps.borrow().last() == Some(&true));
        // 받아 둔 것은 다시 받지 않고, 누가 바꿨으면 다시 받는다.
        let broken: Get = |_| Err(Failure::new(Reason::Server, "no").into());
        assert!(receive(broken, dir.path(), &good, &watch).is_ok());
        fs::write(&path, b"someone wrote it").unwrap();
        // 연결이 끊긴 것으로 보고 기다리지 않게 바로 그만둔다.
        cancel.store(true, Ordering::Relaxed);
        assert!(receive(broken, dir.path(), &good, &watch).is_err());
        cancel.store(false, Ordering::Relaxed);
        assert_eq!(fs::read(receive(get, dir.path(), &good, &watch).unwrap()).unwrap(), APK);

        // 더 새로운 것을 받으면 앞의 것은 지운다.
        let newer = receive(get, dir.path(), &release("1.3.0", APK), &watch).unwrap();
        assert!(!path.exists() && newer.exists());
        let old = folder(dir.path()).join("1.1.0.part");
        fs::write(&old, b"half").unwrap();
        tidy_until(|| !old.exists(), dir.path(), "1.2.0");
        assert!(newer.exists());
        tidy_until(|| !newer.exists(), dir.path(), "1.3.0");
    }

    /// PC에는 APK를 읽는 것이 없다. 읽지 못하는 파일을 설치하지 않는 것과 같은 길이다.
    #[test]
    fn a_file_that_cannot_be_read_is_not_installed() {
        assert_eq!(hand_to_system(Path::new("none"), &release("1.2.0", APK), true, &|| false), Err(Trouble::Refused));
    }

    #[test]
    fn a_received_version_is_offered_again_after_a_restart() {
        let (dir, cancel) = (tempdir().unwrap(), AtomicBool::new(false));
        let watch = Watch { cancel: &cancel, report: &|_| {}, metered: None };
        let get: Get = |_| Ok(answer(200, APK));
        let kept = |mine| prepared(dir.path(), mine);
        assert_eq!(kept("1.0.0"), None);
        let new = release("1.2.0", APK);
        let path = receive(get, dir.path(), &new, &watch).unwrap();
        assert_eq!(kept("1.1.0"), Some(Prepared { release: new.clone(), asks: false }));
        assert_eq!(kept("1.2.0"), None);
        // 사용자가 답해야 한다고 적은 것은 다시 받아도 남는다.
        remember(&folder(dir.path()), &new, true).unwrap();
        receive(get, dir.path(), &new, &watch).unwrap();
        assert!(kept("1.1.0").unwrap().asks);
        // 더 새로운 버전은 다시 저절로 해 본다.
        receive(get, dir.path(), &release("1.3.0", APK), &watch).unwrap();
        let newer = kept("1.1.0").unwrap();
        assert!(newer.release.version.to_string() == "1.3.0" && !newer.asks && !path.exists());
        // 파일이 없으면 준비된 것이 아니다.
        fs::remove_file(folder(dir.path()).join("1.3.0.apk")).unwrap();
        assert_eq!(kept("1.1.0"), None);
    }

    /// 저절로 받는 중에 사용자가 누르면, 하던 것이 멈추고 사용자가 시킨 것을 한다.
    #[test]
    fn what_the_user_asks_for_comes_first() {
        let turn = Turn::take_over().unwrap();
        STOPPED.store(false, Ordering::Relaxed);
        let in_background = std::thread::spawn(move || {
            let _turn = turn;
            while !STOPPED.load(Ordering::Relaxed) {
                std::thread::yield_now();
            }
        });
        assert!(Turn::take_over().is_some());
        in_background.join().unwrap();
    }

    #[test]
    fn an_installation_without_an_answer_is_given_up() {
        let (short, long) = (Duration::from_millis(30), Duration::from_secs(60));
        hand_over(7);
        assert_eq!(wait_for(7, short), Ended::Waits);
        for (given, expected) in [
            (Reply::Asks, Ended::Waits),
            (Reply::Canceled, Ended::Canceled),
            (Reply::Failed, Ended::Failed(Trouble::Install)),
        ] {
            hand_over(8);
            let waiting = std::thread::spawn(move || wait_for(8, long));
            // 앞에서 버린 설치의 답은 이 설치의 것이 아니다.
            answer_to(7, Reply::Canceled);
            answer_to(8, given);
            assert_eq!(waiting.join().unwrap(), expected);
        }
        hand_over(9);
        let waiting = std::thread::spawn(move || wait_for(9, long));
        hand_over(10);
        assert_eq!(waiting.join().unwrap(), Ended::Replaced);
    }
}
