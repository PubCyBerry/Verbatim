//! 앱을 다시 시작해도 남아야 하는 값. 앱 내부 저장소의 JSON 파일에 적는다.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    panic,
    path::{Path, PathBuf},
    process,
    sync::Mutex,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use verbatim_core::{catalog::Model, check::DeviceCheck, guard::is_guarded, polish::Tongue, settings::Settings};
use verbatim_engine::error;

use crate::driver::{DriverCall, Interrupted, Unfinished};

const SETTINGS: &str = "settings.json";
const NPU_BLOCKED: &str = "npu-blocked.json";
const CHECKS: &str = "npu-checks.json";
const DRIVER_CALL: &str = "driver-call.json";
const INTERRUPTED: &str = "driver-interrupted.json";
const PANICKED: &str = "panicked.txt";
const ASKED: &str = "notification-requests.json";
/// 알림 권한을 요청하는 횟수. 답하지 않고 닫을 수 있고, 닫았는지 거부했는지는 알 수 없다. 두 번 거부하면 시스템이 더 묻지 않는다.
const MOST_REQUESTS: u8 = 3;
const INSTRUCTION: &str = "tidying-instructions.json";
/// 지난 판이 언어를 적지 않고 쓰던 파일.
const OLD_INSTRUCTION: &str = "tidying-instruction.json";
const WRITER_CHECKS: &str = "writer-checks.json";
const SPOKEN: &str = "spoken-language.json";
const EXPLAINED_IMAGES: &str = "explained-images.json";
const TOLD_IMAGES: &str = "told-images.json";
pub const TOLD_TAPE: &str = "told-recording.json";
pub const TOLD_MANNER: &str = "told-manner.json";
const DOWNLOADS: &str = "downloads.json";
const DROPPED: &str = "dropped-models.json";

/// NPU가 모델을 올바르게 실행하는지 확인한 결과. 앱을 다시 설치하거나 업데이트하면 다시 확인한다.
#[derive(Default, Serialize, Deserialize)]
struct Checks {
    app_version: String,
    /// 확인한 앱이 설치되어 있던 폴더. 적혀 있지 않은 파일은 다른 설치의 것으로 본다.
    #[serde(default)]
    install: PathBuf,
    /// key는 모델의 id.
    results: BTreeMap<String, DeviceCheck>,
    /// 확인한 NPU용 파일을 구별하는 값. key는 모델의 id.
    #[serde(default)]
    files: BTreeMap<String, String>,
    /// 확인을 통과한 적이 있는 모델을 NPU로 잇달아 열지 못한 횟수. key는 모델의 id.
    #[serde(default)]
    misses: BTreeMap<String, u32>,
}

/// 언어 모델의 파일에서 열 때 확인하지 않는 부분을 확인한 결과.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriterCheck {
    /// 확인한 때(epoch ms).
    pub at: u64,
    /// 두 번 모두 다르게 읽혔거나 읽지 못했는지 여부.
    pub suspect: bool,
}

/// 읽어 저장한 다듬는 지시문. 지난 판은 모델 하나만 적었고, 그 파일은 읽지 않은 것으로 본다.
#[derive(Default, Serialize, Deserialize)]
struct Instructions {
    install: PathBuf,
    /// 읽은 언어의 코드. key는 모델의 id.
    models: BTreeMap<String, BTreeSet<String>>,
}

/// 다듬는 언어의 코드.
pub fn code_of(tongue: Tongue) -> &'static str {
    match tongue {
        Tongue::Korean => "ko",
        Tongue::English => "en",
        Tongue::Japanese => "ja",
    }
}

pub struct Prefs {
    dir: PathBuf,
    /// 앱이 설치된 폴더. 설치하거나 업데이트할 때마다 바뀐다.
    install: PathBuf,
    checks: Mutex<Checks>,
}

impl Prefs {
    /// `dir`은 앱 내부 저장소의 `files` 폴더, `install`은 앱이 설치된 폴더.
    pub fn open(dir: &Path, install: &Path, app_version: &str) -> Self {
        let same = |checks: &Checks| checks.app_version == app_version && checks.install == install;
        let checks = read(&dir.join(CHECKS)).filter(same).unwrap_or_else(|| Checks {
            app_version: app_version.to_owned(),
            install: install.to_owned(),
            ..Checks::default()
        });
        Self { dir: dir.to_owned(), install: install.to_owned(), checks: Mutex::new(checks) }
    }

    pub fn settings(&self) -> Settings {
        saved_settings(&self.dir)
    }

    /// 이 언어를 다듬는 지시문을 이 모델로 읽어 저장했는지 여부. 앱을 업데이트하면 지시문이 바뀌었을 수 있어 다시 읽는다.
    pub fn has_read_instruction(&self, model: Model, tongue: Tongue) -> bool {
        self.instructions().models.get(model.id).is_some_and(|read| read.contains(code_of(tongue)))
    }

    pub fn note_instruction(&self, model: Model, tongue: Tongue) {
        let mut read = self.instructions();
        if !read.models.entry(model.id.to_owned()).or_default().insert(code_of(tongue).to_owned()) {
            return;
        }
        let _ = fs::remove_file(self.dir.join(OLD_INSTRUCTION));
        if let Err(e) = write(&self.dir.join(INSTRUCTION), &read) {
            error!("Verbatim", "could not note the instruction: {e}");
        }
    }

    /// 모델을 지우면 저장한 지시문도 없어진다.
    pub fn forget_instruction(&self, model: Model) {
        let mut read = self.instructions();
        if read.models.remove(model.id).is_some() {
            let _ = write(&self.dir.join(INSTRUCTION), &read);
        }
    }

    fn instructions(&self) -> Instructions {
        let path = self.dir.join(INSTRUCTION);
        let same = |read: &Instructions| read.install == self.install;
        let none = || Instructions { install: self.install.clone(), ..Instructions::default() };
        path.exists().then(|| read(&path)).flatten().filter(same).unwrap_or_else(none)
    }

    /// 언어 모델의 파일 전체를 마지막으로 확인한 결과.
    pub fn writer_check(&self, model: Model) -> Option<WriterCheck> {
        self.writer_checks().remove(model.id)
    }

    pub fn note_writer_check(&self, model: Model, check: WriterCheck) {
        let mut checks = self.writer_checks();
        checks.insert(model.id.to_owned(), check);
        if let Err(e) = write(&self.dir.join(WRITER_CHECKS), &checks) {
            error!("Verbatim", "could not note the check: {e}");
        }
    }

    /// 파일을 지우면 그 결과도 버린다.
    pub fn forget_writer_check(&self, model: Model) {
        let mut checks = self.writer_checks();
        if checks.remove(model.id).is_some() {
            let _ = write(&self.dir.join(WRITER_CHECKS), &checks);
        }
    }

    fn writer_checks(&self) -> BTreeMap<String, WriterCheck> {
        let path = self.dir.join(WRITER_CHECKS);
        path.exists().then(|| read(&path)).flatten().unwrap_or_default()
    }

    /// 음성 키보드로 마지막에 말한 언어의 코드.
    pub fn spoken(&self) -> Option<String> {
        let path = self.dir.join(SPOKEN);
        path.exists().then(|| read(&path)).flatten()
    }

    pub fn note_spoken(&self, code: &str) {
        if let Err(e) = write(&self.dir.join(SPOKEN), &code) {
            error!("Verbatim", "could not note the language: {e}");
        }
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        save(&self.dir.join(SETTINGS), settings)
    }

    /// NPU를 찾던 중 앱이 종료된 적이 있어 NPU를 쓰지 않는지 여부. 앱을 다시 설치하거나 업데이트했으면 다시 찾는다.
    pub fn npu_blocked(&self) -> bool {
        read::<PathBuf>(&self.dir.join(NPU_BLOCKED)).is_some_and(|install| install == self.install)
    }

    pub fn block_npu(&self, blocked: bool) {
        let path = self.dir.join(NPU_BLOCKED);
        let _ = if blocked { write(&path, &self.install) } else { fs::remove_file(path) };
    }

    pub fn check(&self, model: Model) -> Option<DeviceCheck> {
        self.checks.lock().unwrap().results.get(model.id).cloned()
    }

    pub fn save_check(&self, model: &str, check: DeviceCheck) {
        let mut checks = self.checks.lock().unwrap();
        checks.results.insert(model.to_owned(), check);
        checks.misses.remove(model);
        let _ = write(&self.dir.join(CHECKS), &*checks);
    }

    /// 지금 있는 NPU용 파일을 적는다. 적혀 있던 파일과 다르면 그 파일의 확인 결과를 지우고 true를 돌려준다.
    pub fn note_npu_files(&self, model: Model, stamp: String) -> bool {
        let mut checks = self.checks.lock().unwrap();
        if checks.files.get(model.id) == Some(&stamp) {
            return false;
        }
        checks.files.insert(model.id.to_owned(), stamp);
        checks.results.remove(model.id);
        checks.misses.remove(model.id);
        let _ = write(&self.dir.join(CHECKS), &*checks);
        true
    }

    pub fn remove_check(&self, model: Model) {
        let mut checks = self.checks.lock().unwrap();
        checks.results.remove(model.id);
        checks.misses.remove(model.id);
        let _ = write(&self.dir.join(CHECKS), &*checks);
    }

    /// 다음에 열 때 다시 확인하도록 결과를 지우고, 통과한 적이 있다는 것은 남긴다.
    pub fn doubt_check(&self, model: Model) {
        let mut checks = self.checks.lock().unwrap();
        if checks.results.remove(model.id).is_some_and(|check| check.passed()) {
            checks.misses.entry(model.id.to_owned()).or_default();
        }
        let _ = write(&self.dir.join(CHECKS), &*checks);
    }

    /// NPU로 열지 못했다고 적고, 잇달아 몇 번째인지 돌려준다. 확인을 통과한 적이 없는 모델이면 적지 않고 `None`.
    pub fn count_miss(&self, model: Model) -> Option<u32> {
        let mut checks = self.checks.lock().unwrap();
        let passed = checks.results.get(model.id).is_some_and(DeviceCheck::passed);
        if !passed && !checks.misses.contains_key(model.id) {
            return None;
        }
        let misses = checks.misses.entry(model.id.to_owned()).or_default();
        *misses += 1;
        let count = *misses;
        let _ = write(&self.dir.join(CHECKS), &*checks);
        Some(count)
    }

    /// NPU로 열었으므로 열지 못한 횟수를 지운다.
    pub fn clear_misses(&self, model: Model) {
        let mut checks = self.checks.lock().unwrap();
        if checks.misses.remove(model.id).is_some() {
            let _ = write(&self.dir.join(CHECKS), &*checks);
        }
    }

    /// 알림 권한을 더 요청해도 되면 요청한 것으로 세고 true를 돌려준다.
    pub fn may_request_notifications(&self) -> bool {
        let path = self.dir.join(ASKED);
        let asked: u8 = read(&path).unwrap_or_default();
        asked < MOST_REQUESTS && write(&path, &(asked + 1)).is_ok()
    }

    /// 받기 시작했지만 아직 다 받지 못한 파일. key는 파일을 구분하는 이름이고, 값은 데이터 요금이 들지 않는 연결로만 받는지 여부다.
    pub fn downloads(&self) -> BTreeMap<String, bool> {
        let path = self.dir.join(DOWNLOADS);
        path.exists().then(|| read(&path)).flatten().unwrap_or_default()
    }

    /// 다 받았거나 사용자가 취소해 이어 받지 않을 파일을 뺀다.
    pub fn forget_download(&self, key: &str) {
        self.change_downloads(|wanted| wanted.retain(|known, _| known != key));
    }

    /// 받는 파일을 `change`대로 고쳐 적는다. 한 번에 한 스레드에서만 부른다.
    pub fn change_downloads(&self, change: impl FnOnce(&mut BTreeMap<String, bool>)) {
        let before = self.downloads();
        let mut after = before.clone();
        change(&mut after);
        if after != before
            && let Err(e) = write(&self.dir.join(DOWNLOADS), &after)
        {
            error!("Verbatim", "could not note the downloads: {e}");
        }
    }

    /// 사용자가 지운 모델의 id. 직접 받으면 빠진다.
    pub fn dropped(&self) -> BTreeSet<String> {
        let path = self.dir.join(DROPPED);
        path.exists().then(|| read(&path)).flatten().unwrap_or_default()
    }

    pub fn note_dropped(&self, model: Model, dropped: bool) {
        let mut all = self.dropped();
        let changed = if dropped { all.insert(model.id.to_owned()) } else { all.remove(model.id) };
        if changed && let Err(e) = write(&self.dir.join(DROPPED), &all) {
            error!("Verbatim", "could not note the deleted model: {e}");
        }
    }

    /// 사진을 왜 보려고 하는지 설명한 적이 있는지 여부.
    pub fn explained_images(&self) -> bool {
        self.dir.join(EXPLAINED_IMAGES).exists()
    }

    pub fn explain_images(&self) {
        let _ = write(&self.dir.join(EXPLAINED_IMAGES), &true);
    }

    /// `notice`를 알린 적이 없으면 알린 것으로 적고 true를 돌려준다.
    pub fn is_first(&self, notice: &str) -> bool {
        let path = self.dir.join(notice);
        let first = !path.exists();
        if first {
            let _ = write(&path, &true);
        }
        first
    }

    /// 사진을 볼 수 없다고 음성 키보드에서 알린 적이 없으면 알린 것으로 적고 true를 돌려준다. 이때 앱에서 한 번 더 설명하게 한다.
    pub fn first_image_notice(&self) -> bool {
        let path = self.dir.join(TOLD_IMAGES);
        let first = !path.exists();
        if first {
            let _ = write(&path, &true);
            let _ = fs::remove_file(self.dir.join(EXPLAINED_IMAGES));
        }
        first
    }

    /// 드라이버 코드를 실행하기 시작한다.
    pub fn enter(&self, call: &DriverCall) {
        let _ = write(&self.dir.join(DRIVER_CALL), &Unfinished { call: call.clone(), pid: process::id() });
    }

    /// 드라이버 코드가 끝났다. 오류를 돌려준 것도 끝난 것이다.
    pub fn exit(&self, call: &DriverCall) {
        let _ = fs::remove_file(self.dir.join(DRIVER_CALL));
        if self.interrupted().is_some_and(|before| before.call == *call) {
            self.set_interrupted(None);
        }
    }

    /// 지난 실행이 끝내지 못한 일. 읽으면서 지운다. 정상적으로 끝났으면 `None`.
    pub fn take_unfinished(&self) -> Option<Unfinished> {
        let path = self.dir.join(DRIVER_CALL);
        let unfinished = read(&path);
        let _ = fs::remove_file(path);
        unfinished
    }

    /// lock을 잡은 채 panic이 나서 더 쓸 수 없는지 여부.
    pub fn is_broken(&self) -> bool {
        self.checks.is_poisoned()
    }

    /// 이제부터 앱을 끝내는 panic이 나면 끝나기 전에 이 프로세스의 번호를 적는다.
    pub fn record_panics(&self) {
        let path = self.dir.join(PANICKED);
        let before = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if is_guarded() {
                return before(info);
            }
            // 앞의 실행이 적은 것을 읽기 전일 수 있으므로 덮어쓰지 않고 덧붙인다. 적지 못해도 할 수 있는 일이 없다.
            let file = OpenOptions::new().create(true).append(true).open(&path);
            let _ = file.and_then(|mut file| file.write_all(format!("{}\n", process::id()).as_bytes()));
            before(info);
        }));
    }

    /// panic으로 끝난 앞의 프로세스들. 읽으면서 지운다.
    pub fn take_panicked(&self) -> Vec<u32> {
        let path = self.dir.join(PANICKED);
        let text = fs::read_to_string(&path).unwrap_or_default();
        let _ = fs::remove_file(path);
        text.lines().filter_map(|line| line.parse().ok()).collect()
    }

    pub fn interrupted(&self) -> Option<Interrupted> {
        read(&self.dir.join(INTERRUPTED))
    }

    pub fn set_interrupted(&self, interrupted: Option<Interrupted>) {
        let path = self.dir.join(INTERRUPTED);
        let _ = match interrupted {
            Some(interrupted) => write(&path, &interrupted),
            None => fs::remove_file(path),
        };
    }
}

/// `dir`에 저장한 설정. 저장한 것이 없으면 0.6.1까지의 앱이 저장한 설정을 읽는다.
pub fn saved_settings(dir: &Path) -> Settings {
    if let Some(settings) = read_kept::<Settings>(&dir.join(SETTINGS)) {
        return settings.upgrade();
    }
    let old = dir.with_file_name("shared_prefs").join("settings.xml");
    fs::read_to_string(old).map(|xml| Settings::from_shared_prefs(&xml)).unwrap_or_default()
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = fs::read(path).ok()?;
    // 오류의 설명에는 파일의 내용이 들어갈 수 있다.
    let place = |e: &serde_json::Error| format!("{:?} error at line {} column {}", e.classify(), e.line(), e.column());
    serde_json::from_slice(&text).inspect_err(|e| error!("Verbatim", "{}: {}", path.display(), place(e))).ok()
}

/// [`read`]와 같고, 읽을 수 없는 파일은 이름을 바꿔 남겨 둔다. 그대로 두면 다음에 저장할 때 덮어쓴다.
///
/// 배운 낱말과 사용량에는 쓰지 않는다. 사용자가 지운 뒤에도 남긴 파일에 그 내용이 남는다.
pub fn read_kept<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let value = read(path);
    // 빈 파일에는 남길 것이 없다.
    if value.is_none() && fs::metadata(path).is_ok_and(|file| file.len() > 0) {
        let names = (1..).map(|number| path.with_extension(format!("unreadable-{number}")));
        let aside = names.into_iter().find(|name| !name.exists()).expect("the names never end");
        error!("Verbatim", "keeping {} as {}", path.display(), aside.display());
        let _ = fs::rename(path, aside);
    }
    value
}

/// 쓰는 도중에 프로세스가 죽어도 앞의 내용이 남도록 다른 파일에 쓴 뒤 이름을 바꾼다. 실패하면 로그도 남긴다.
///
/// 저장한 직후에 휴대폰이 강제로 꺼지면 빈 파일이 남을 수 있다. 사용자가 만든 것은 [`save`]로 쓴다.
pub fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    replace(path, &to_json(value), false)
}

/// [`write`]와 같고, 내용이 저장 장치에 다 옮겨진 뒤에 이름을 바꾼다. 오래 걸릴 수 있으므로 메인 스레드에서 부르지 않는다.
pub fn save(path: &Path, value: &impl Serialize) -> io::Result<()> {
    replace(path, &to_json(value), true)
}

fn to_json(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).expect("the value has only string keys")
}

/// 파일의 내용을 `text`로 바꾼다. `synced`이면 휴대폰이 바로 꺼져도 앞의 내용이나 새 내용이 온전히 남는다.
pub fn replace(path: &Path, text: &[u8], synced: bool) -> io::Result<()> {
    let new = path.with_extension("tmp");
    let write = || {
        let mut file = File::create(&new)?;
        file.write_all(text)?;
        if synced {
            file.sync_all()?;
        }
        drop(file);
        fs::rename(&new, path)
    };
    write().inspect_err(|e| {
        error!("Verbatim", "could not save {}: {e}", path.display());
        let _ = fs::remove_file(&new);
    })
}

#[cfg(test)]
mod tests {
    use std::thread;

    use tempfile::tempdir;
    use verbatim_core::{catalog, guard::catch};

    use super::*;
    use crate::panics::HOOK;

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("dictionary.json");
        for (number, broken) in [(1, "[{\"word\":\"Hexa"), (2, "\0\0\0\0")] {
            fs::write(&path, broken).unwrap();
            assert_eq!(read_kept::<Vec<u32>>(&path), None);
            save(&path, &[number]).unwrap();
            assert_eq!(read_kept::<Vec<u32>>(&path), Some(vec![number]));
            let aside = dir.path().join(format!("dictionary.unreadable-{number}"));
            assert_eq!(fs::read_to_string(aside).unwrap(), broken);
        }
        // 없거나 빈 파일에는 남길 것이 없다.
        fs::write(&path, "").unwrap();
        assert_eq!(read_kept::<Vec<u32>>(&path), None);
        assert_eq!(read_kept::<Vec<u32>>(&dir.path().join("none.json")), None);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    fn the_keyboard_tells_of_images_once_and_the_app_explains_again() {
        let dir = tempdir().unwrap();
        let prefs = Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        // 앱의 창을 닫은 적이 있는 사람
        prefs.explain_images();
        assert!(prefs.first_image_notice());
        assert!(!prefs.explained_images());
        prefs.explain_images();
        assert!(!prefs.first_image_notice());
        assert!(prefs.explained_images());
    }

    #[test]
    fn values_survive_a_restart() {
        let dir = tempdir().unwrap();
        let prefs = Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        let settings = Settings { clean: false, number_row: false, ..prefs.settings() };
        prefs.save_settings(&settings).unwrap();
        assert!(!prefs.npu_blocked());
        prefs.block_npu(true);
        prefs.save_check(catalog::DEFAULT.id, DeviceCheck::failed("wrong"));
        prefs.enter(&DriverCall::Probe);
        for _ in 0..MOST_REQUESTS {
            assert!(prefs.may_request_notifications());
        }

        let prefs = Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        assert_eq!(prefs.settings(), settings);
        assert!(prefs.npu_blocked());
        assert_eq!(prefs.check(catalog::DEFAULT), Some(DeviceCheck::failed("wrong")));
        assert_eq!(prefs.take_unfinished(), Some(Unfinished { call: DriverCall::Probe, pid: process::id() }));
        assert_eq!(prefs.take_unfinished(), None);
        assert!(!prefs.may_request_notifications());

        prefs.remove_check(catalog::DEFAULT);
        assert_eq!(prefs.check(catalog::DEFAULT), None);
    }

    #[test]
    fn instructions_are_noted_for_each_language_until_the_app_changes() {
        let dir = tempdir().unwrap();
        let [writer, other, ..] = catalog::WRITERS;
        // 지난 판은 언어를 적지 않았다.
        write(&dir.path().join(OLD_INSTRUCTION), &(writer.id, "a")).unwrap();
        let prefs = Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        assert!(!prefs.has_read_instruction(writer, Tongue::Korean));
        prefs.note_instruction(writer, Tongue::Korean);
        assert!(!dir.path().join(OLD_INSTRUCTION).exists());
        prefs.note_instruction(writer, Tongue::English);
        let read = |prefs: &Prefs, model| Tongue::ALL.map(|tongue| prefs.has_read_instruction(model, tongue));
        assert_eq!(read(&prefs, writer), [true, true, false]);
        assert_eq!(read(&prefs, other), [false; 3]);
        // 다른 모델로 읽어도 앞의 모델로 읽은 것이 남는다.
        prefs.note_instruction(other, Tongue::Japanese);
        assert_eq!((read(&prefs, writer), read(&prefs, other)), ([true, true, false], [false, false, true]));
        assert_eq!(read(&Prefs::open(dir.path(), Path::new("b"), "1.0.0"), writer), [false; 3]);
        prefs.forget_instruction(writer);
        assert_eq!((read(&prefs, writer), read(&prefs, other)), ([false; 3], [false, false, true]));

        // 모델 하나만 적던 파일.
        let old = r#"{"model":"gemma-4-e2b-q4_0","install":"a","tongues":["ko"]}"#;
        fs::write(dir.path().join(INSTRUCTION), old).unwrap();
        assert_eq!(read(&prefs, writer), [false; 3]);
        prefs.note_instruction(writer, Tongue::Korean);
        assert_eq!(read(&prefs, writer), [true, false, false]);

        assert_eq!(prefs.spoken(), None);
        prefs.note_spoken("en");
        assert_eq!(Prefs::open(dir.path(), Path::new("b"), "1.0.1").spoken().as_deref(), Some("en"));
    }

    #[test]
    fn a_new_install_looks_for_the_npu_again() {
        let dir = tempdir().unwrap();
        let open = |install: &str| Prefs::open(dir.path(), Path::new(install), "1.0.0");
        open("a").block_npu(true);
        assert!(open("a").npu_blocked());
        assert!(!open("b").npu_blocked());

        open("b").block_npu(true);
        open("b").block_npu(false);
        assert!(!open("b").npu_blocked());
    }

    #[test]
    fn panics_are_recorded_until_they_are_read() {
        let _hook = HOOK.lock().unwrap();
        let dir = tempdir().unwrap();
        let prefs = Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        assert!(prefs.take_panicked().is_empty());
        // 앞의 실행도 panic으로 끝났고, 그 기록을 읽기 전에 다시 panic이 났다.
        fs::write(dir.path().join(PANICKED), "1\n").unwrap();
        prefs.record_panics();
        assert_eq!(catch(|| -> u8 { panic!("expected by the test") }), None);
        assert_eq!(fs::read_to_string(dir.path().join(PANICKED)).unwrap().lines().count(), 1);
        thread::spawn(|| panic!("expected by the test")).join().unwrap_err();
        drop(panic::take_hook());

        let panicked = prefs.take_panicked();
        assert_eq!(panicked[0], 1);
        assert!(panicked[1..].contains(&process::id()));
        assert!(prefs.take_panicked().is_empty());
    }

    #[test]
    fn only_finishing_the_same_call_clears_its_count() {
        let dir = tempdir().unwrap();
        let prefs = Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        let interrupted = Interrupted { call: DriverCall::FirstRun("nano".to_owned(), 0), times: 2 };
        prefs.set_interrupted(Some(interrupted.clone()));
        for call in [DriverCall::Probe, DriverCall::Open("nano".to_owned()), DriverCall::FirstRun("nano".to_owned(), 2)]
        {
            prefs.enter(&call);
            prefs.exit(&call);
            assert_eq!(prefs.take_unfinished(), None);
            assert_eq!(prefs.interrupted(), Some(interrupted.clone()));
        }
        prefs.exit(&interrupted.call);
        assert_eq!(prefs.interrupted(), None);
    }

    #[test]
    fn a_check_is_dropped_when_the_npu_files_change() {
        let dir = tempdir().unwrap();
        let model = catalog::DEFAULT;
        let prefs = Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        assert!(prefs.note_npu_files(model, "encoder_0.bin 5 1".to_owned()));
        prefs.save_check(model.id, DeviceCheck::default());

        let prefs = Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        assert!(!prefs.note_npu_files(model, "encoder_0.bin 5 1".to_owned()));
        assert!(prefs.check(model).is_some());
        assert_eq!(prefs.count_miss(model), Some(1));
        assert!(prefs.note_npu_files(model, "encoder_0.bin 5 2".to_owned()));
        assert_eq!((prefs.check(model), prefs.count_miss(model)), (None, None));
    }

    #[test]
    fn misses_are_counted_only_after_a_passed_check() {
        let dir = tempdir().unwrap();
        let model = catalog::DEFAULT;
        let open = || Prefs::open(dir.path(), Path::new("a"), "1.0.0");
        let prefs = open();
        assert_eq!(prefs.count_miss(model), None);
        prefs.save_check(model.id, DeviceCheck::failed("wrong"));
        assert_eq!(prefs.count_miss(model), None);
        prefs.doubt_check(model);
        assert_eq!(prefs.count_miss(model), None);

        // 앱을 다시 시작해도 이어서 세고, 한 번 열면 처음부터 센다.
        prefs.save_check(model.id, DeviceCheck::default());
        assert_eq!((prefs.count_miss(model), open().count_miss(model)), (Some(1), Some(2)));
        let prefs = open();
        prefs.clear_misses(model);
        assert_eq!(open().count_miss(model), Some(1));

        // 전사하다가 실패해 결과를 지웠어도 통과한 적이 있는 모델이다.
        let prefs = open();
        prefs.doubt_check(model);
        assert_eq!((prefs.check(model), prefs.count_miss(model)), (None, Some(2)));
        prefs.remove_check(model);
        assert_eq!(open().count_miss(model), None);
    }

    #[test]
    fn checks_belong_to_one_install() {
        let dir = tempdir().unwrap();
        let known = |install: &str, version| {
            Prefs::open(dir.path(), Path::new(install), version).check(catalog::DEFAULT).is_some()
        };
        Prefs::open(dir.path(), Path::new("a"), "1.0.0").save_check(catalog::DEFAULT.id, DeviceCheck::failed("ended"));
        assert_eq!([known("a", "1.0.0"), known("a", "1.0.1"), known("b", "1.0.0")], [true, false, false]);

        // 설치된 폴더를 적지 않던 앱이 저장한 파일. 읽을 수는 있고, 다른 설치의 것으로 본다.
        let path = dir.path().join(CHECKS);
        let mut old: serde_json::Value = read(&path).unwrap();
        old.as_object_mut().unwrap().remove("install").unwrap();
        write(&path, &old).unwrap();
        assert!(read::<Checks>(&path).is_some());
        assert!(!known("a", "1.0.0"));
    }

    #[test]
    fn settings_of_the_previous_app_are_taken_over() {
        let root = tempdir().unwrap();
        let files = root.path().join("files");
        fs::create_dir_all(&files).unwrap();
        fs::create_dir_all(root.path().join("shared_prefs")).unwrap();
        let xml = r#"<map><string name="model">nano-q8_0</string><int name="threads" value="5" /></map>"#;
        fs::write(root.path().join("shared_prefs/settings.xml"), xml).unwrap();
        let prefs = Prefs::open(&files, Path::new("a"), "1.0.0");
        assert_eq!((prefs.settings().model, prefs.settings().threads), (catalog::ALIGNER, 0));
        prefs.save_settings(&Settings::default()).unwrap();
        assert_eq!(prefs.settings(), Settings::default());
    }
}
