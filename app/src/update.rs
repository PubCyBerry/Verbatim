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
    /// 쓰기 시작해 그만두었다.
    InUse,
    /// 그사이에 새로 맡겼다. 결과는 그쪽이 본다.
    Replaced,
}

/// 받은 APK를 설치하는 시스템. 시험에서는 말하기 시작하는 때를 끼워 넣을 수 있는 것으로 바꾼다.
trait System {
    /// 파일을 옮기고 그 번호를 돌려준다. 몇 초가 걸린다.
    fn copy(&self) -> std::result::Result<i32, String>;
    /// 옮긴 것의 설치를 맡긴다.
    fn commit(&self, session: i32) -> std::result::Result<(), String>;
    /// 버린다. 시스템이 이미 설치하고 있으면 버려지지 않는다.
    fn abandon(&self, session: i32);
    /// 설치하는 동안 앱이 저절로 하는 일을 새로 시작하지 않게 한다.
    fn hold_work(&self, on: bool);
}

struct Phone<'a> {
    path: &'a Path,
    release: &'a Release,
    by_user: bool,
}

impl System for Phone<'_> {
    fn copy(&self) -> std::result::Result<i32, String> {
        platform::copy_for_install(self.path, self.release)
    }

    fn commit(&self, session: i32) -> std::result::Result<(), String> {
        platform::commit_install(session, self.release, self.by_user)
    }

    fn abandon(&self, session: i32) {
        platform::abandon(session);
    }

    fn hold_work(&self, on: bool) {
        if let Some(controller) = CONTROLLER.get() {
            controller.hold_work(on);
        }
    }
}

/// 받은 파일이 이 앱의 새 버전인지 보고 설치한다. 설치되면 프로세스가 끝나 돌아오지 않는다.
///
/// 저절로 하는 것이면 `cancel`이 참이 될 때에도 그만둔다.
pub fn install(turn: Turn, path: &Path, release: &Release, by_user: bool, cancel: &AtomicBool) -> Ended {
    if let Err(trouble) = check(path, release) {
        return Ended::Failed(trouble);
    }
    let stops = || cancel.load(Ordering::Relaxed) || in_use(by_user);
    see_through(turn, &Phone { path, release, by_user }, &stops, PATIENCE)
}

fn check(path: &Path, release: &Release) -> std::result::Result<(), Trouble> {
    let packages = platform::inspect(path).and_then(|new| Ok((new, platform::installed()?)));
    let (new, mine) = packages.map_err(|e| {
        error!("Verbatim", "update: the file cannot be read: {e}");
        Trouble::Refused
    })?;
    new.replaces(&mine, release).map_err(|why| {
        error!("Verbatim", "update: refused, {why}");
        _ = fs::remove_file(path);
        Trouble::Refused
    })
}

/// 옮기고, 맡기고, 끝날 때까지 지켜본다.
///
/// 설치가 끝나는 순간에 프로세스도 끝난다. 그러므로 쓰기 시작했는지(`in_use`)를 맡기기 바로 전과, 맡긴 뒤 답이 올 때까지 계속 보고, 쓰기 시작했으면
/// 바로 버린다. 기다리는 동안 사용자가 다시 누를 수 있도록 `turn`은 맡기자마자 놓는다.
fn see_through(turn: Turn, system: &dyn System, in_use: &dyn Fn() -> bool, patience: Duration) -> Ended {
    /// 어느 길로 끝나도 미뤄 둔 일을 다시 하게 한다.
    struct Held<'a>(&'a dyn System);
    impl Drop for Held<'_> {
        fn drop(&mut self) {
            self.0.hold_work(false);
        }
    }
    let fails = |e| {
        error!("Verbatim", "update: {e}");
        Ended::Failed(Trouble::Install)
    };
    // 앞에서 맡긴 것을 지켜보던 쪽은 여기에서 끝난다. 그것을 버렸다는 답이 이 설치의 답으로 읽히지 않는다.
    hand_over(0);
    let session = match system.copy() {
        Ok(session) => session,
        Err(e) => return fails(e),
    };
    // 쓰고 있는지 보기 전에 미뤄야, 본 뒤에 시작하는 일이 없다.
    system.hold_work(true);
    let _held = Held(system);
    if in_use() {
        system.abandon(session);
        return Ended::InUse;
    }
    hand_over(session);
    if let Err(e) = system.commit(session) {
        system.abandon(session);
        return fails(e);
    }
    drop(turn);
    let ended = wait_for(session, patience, in_use);
    if matches!(ended, Ended::Waits | Ended::InUse) {
        info!("Verbatim", "update: given up, {ended:?}");
        // 답하지 않은 창이 나중에 눌려 갑자기 설치되지 않게 한다.
        system.abandon(session);
    }
    ended
}

/// `session`의 답을 `patience`까지 기다린다.
fn wait_for(session: i32, patience: Duration, in_use: &dyn Fn() -> bool) -> Ended {
    /// 쓰기 시작했는지 보는 간격.
    const GLANCE: Duration = Duration::from_millis(250);
    let until = Instant::now() + patience;
    loop {
        let handed = HANDED.lock().unwrap();
        let handed = *ANSWERED.wait_timeout_while(handed, GLANCE, |now| *now == (session, None)).unwrap().0;
        match handed {
            (now, _) if now != session => return Ended::Replaced,
            (_, Some(Reply::Canceled)) => return Ended::Canceled,
            (_, Some(Reply::Failed)) => return Ended::Failed(Trouble::Install),
            (_, Some(Reply::Asks)) => return Ended::Waits,
            (_, None) if in_use() => return Ended::InUse,
            (_, None) if Instant::now() >= until => return Ended::Waits,
            (_, None) => {}
        }
    }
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

/// 지금 프로세스가 끝나면 안 되는지 여부. 설치하면 프로세스가 끝나므로 그동안에는 하지 않는다.
///
/// 말한 것이나 하던 일을 잃을 때에는 사용자가 시킨 설치도 하지 않는다. 저절로 하는 설치는 화면을 보고 있거나 앱이나 음성 키보드를 열어 두기만 해도
/// 하지 않는다.
fn in_use(by_user: bool) -> bool {
    let controller = CONTROLLER.get();
    controller.is_some_and(|controller| controller.would_lose_work())
        || !by_user && (platform::is_awake() || controller.is_some_and(|controller| controller.in_use()))
}

/// 하루에 한 번 시스템이 부른다. 새 버전이 있으면 Wi-Fi로 받아 설치한다. `cancel`이 참이 되면 그만두고, 받은 것은 남겨 다음에 이어 받는다.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn by_itself(cancel: &AtomicBool) {
    let files = platform::dirs().files;
    if !prefs::saved_settings(&files).updates || in_use(false) {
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
    // 쓰기 시작했으면 다음에 설치한다.
    if install(turn, &path, &release, false, cancel) == Ended::Waits {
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

    /// 맡긴 설치는 프로세스에 하나뿐이다.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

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
        assert_eq!(check(Path::new("none"), &release("1.2.0", APK)), Err(Trouble::Refused));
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

    /// 설치의 단계와, 그때마다 시스템에서 하는 일.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        Copied,
        Committed,
        Abandoned,
        Held(bool),
    }

    /// `talks`의 단계에 이르면 말하기 시작한다.
    struct Fake {
        talks: Option<Step>,
        talking: AtomicBool,
        steps: RefCell<Vec<Step>>,
    }

    impl Fake {
        fn note(&self, step: Step) {
            self.steps.borrow_mut().push(step);
            if self.talks == Some(step) {
                self.talking.store(true, Ordering::Relaxed);
            }
        }

        fn run(talks: Option<Step>) -> (Ended, Vec<Step>) {
            let fake = Self { talks, talking: AtomicBool::new(false), steps: RefCell::default() };
            let turn = Turn::take_over().unwrap();
            let in_use = || fake.talking.load(Ordering::Relaxed);
            let ended = see_through(turn, &fake, &in_use, Duration::from_millis(600));
            (ended, fake.steps.into_inner())
        }
    }

    impl System for Fake {
        fn copy(&self) -> std::result::Result<i32, String> {
            self.note(Step::Copied);
            Ok(70)
        }

        fn commit(&self, _: i32) -> std::result::Result<(), String> {
            self.note(Step::Committed);
            Ok(())
        }

        fn abandon(&self, _: i32) {
            self.note(Step::Abandoned);
        }

        fn hold_work(&self, on: bool) {
            self.note(Step::Held(on));
        }
    }

    /// 말하는 도중에 설치가 끝나면 앱이 닫혀 말한 것을 잃는다. 어느 단계에서 말하기 시작해도 설치를 버린다.
    #[test]
    fn talking_stops_the_installation_at_every_step() {
        let _one = ONE_AT_A_TIME.lock().unwrap();
        let [on, off] = [true, false].map(Step::Held);
        // 파일을 옮기는 동안과, 미루기로 한 바로 뒤.
        for talks in [Step::Copied, on] {
            let expected = vec![Step::Copied, on, Step::Abandoned, off];
            assert_eq!(Fake::run(Some(talks)), (Ended::InUse, expected), "{talks:?}");
        }
        // 맡긴 뒤 답을 기다리는 동안.
        let all = vec![Step::Copied, on, Step::Committed, Step::Abandoned, off];
        assert_eq!(Fake::run(Some(Step::Committed)), (Ended::InUse, all.clone()));
        // 아무도 쓰지 않는데 답이 없으면 사용자를 기다린다.
        assert_eq!(Fake::run(None), (Ended::Waits, all));
    }

    #[test]
    fn an_installation_without_an_answer_is_given_up() {
        let _one = ONE_AT_A_TIME.lock().unwrap();
        let (short, long) = (Duration::from_millis(30), Duration::from_secs(60));
        let idle = || false;
        hand_over(7);
        assert_eq!(wait_for(7, short, &idle), Ended::Waits);
        for (given, expected) in [
            (Reply::Asks, Ended::Waits),
            (Reply::Canceled, Ended::Canceled),
            (Reply::Failed, Ended::Failed(Trouble::Install)),
        ] {
            hand_over(8);
            let waiting = std::thread::spawn(move || wait_for(8, long, &idle));
            // 앞에서 버린 설치의 답은 이 설치의 것이 아니다.
            answer_to(7, Reply::Canceled);
            answer_to(8, given);
            assert_eq!(waiting.join().unwrap(), expected);
        }
        hand_over(9);
        let waiting = std::thread::spawn(move || wait_for(9, long, &idle));
        hand_over(10);
        assert_eq!(waiting.join().unwrap(), Ended::Replaced);
    }
}
