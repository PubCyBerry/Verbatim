//! 앱을 다시 시작해도 남아야 하는 값. 앱 내부 저장소의 JSON 파일에 적는다.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use verbatim_core::{catalog::Model, check::DeviceCheck, device::Backend, settings::Settings};
use verbatim_engine::error;

const SETTINGS: &str = "settings.json";
const BLOCKED: &str = "blocked-backends.json";
const CHECKS: &str = "device-checks.json";
const DRIVER_CALL: &str = "driver-call.json";
const ASKED: &str = "asked-for-notifications.json";

/// GPU나 NPU의 드라이버 코드를 실행하는 일.
///
/// 드라이버 안에서 프로세스가 죽으면 오류로 잡을 수 없고, 같은 설정으로 다시 시작하면 또 죽는다.
/// 실행하기 전에 [`Prefs::enter`]로 적고 끝나면 [`Prefs::exit`]로 지우면, 다음 실행에서
/// [`Prefs::take_unfinished`]로 지난 실행이 어디에서 끝났는지 알 수 있다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriverCall {
    /// GPU 백엔드를 등록하고 장치 목록을 읽는다.
    ProbeGpu,
    /// QNN 라이브러리를 열고 NPU 드라이버에 연결한다.
    ProbeNpu,
    /// 모델을 장치에 올리거나 처음 실행한다.
    Model { model: String, device: String },
}

/// 장치가 모델을 올바르게 실행하는지 확인한 결과. 앱 버전이 바뀌면 다시 확인한다.
#[derive(Default, Serialize, Deserialize)]
struct Checks {
    app_version: String,
    /// key는 모델과 장치의 id.
    results: BTreeMap<String, DeviceCheck>,
}

pub struct Prefs {
    dir: PathBuf,
    checks: Mutex<Checks>,
}

impl Prefs {
    /// `dir`은 앱 내부 저장소의 `files` 폴더.
    pub fn open(dir: &Path, app_version: &str) -> Self {
        let checks = read::<Checks>(&dir.join(CHECKS)).filter(|c| c.app_version == app_version);
        let checks = checks.unwrap_or_else(|| Checks { app_version: app_version.to_owned(), ..Checks::default() });
        Self { dir: dir.to_owned(), checks: Mutex::new(checks) }
    }

    /// 저장한 설정이 없으면 0.6.1까지의 앱이 저장한 설정을 읽는다.
    pub fn settings(&self) -> Settings {
        if let Some(settings) = read(&self.dir.join(SETTINGS)) {
            return settings;
        }
        let old = self.dir.with_file_name("shared_prefs").join("settings.xml");
        fs::read_to_string(old).map(|xml| Settings::from_shared_prefs(&xml)).unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) {
        write(&self.dir.join(SETTINGS), settings);
    }

    /// 장치를 확인하던 중 앱이 종료된 적이 있어 쓰지 않는 백엔드.
    pub fn blocked(&self) -> Vec<Backend> {
        read(&self.dir.join(BLOCKED)).unwrap_or_default()
    }

    pub fn set_blocked(&self, backends: &[Backend]) {
        write(&self.dir.join(BLOCKED), &backends);
    }

    pub fn check(&self, model: Model, device: &str) -> Option<DeviceCheck> {
        self.checks.lock().unwrap().results.get(&check_key(model.id, device)).cloned()
    }

    pub fn save_check(&self, model: &str, device: &str, check: DeviceCheck) {
        let mut checks = self.checks.lock().unwrap();
        checks.results.insert(check_key(model, device), check);
        write(&self.dir.join(CHECKS), &*checks);
    }

    pub fn remove_check(&self, model: Model, device: &str) {
        let mut checks = self.checks.lock().unwrap();
        checks.results.remove(&check_key(model.id, device));
        write(&self.dir.join(CHECKS), &*checks);
    }

    /// 알림 권한을 요청한 적이 없으면 요청한 것으로 적고 true를 돌려준다.
    pub fn first_notification_request(&self) -> bool {
        let path = self.dir.join(ASKED);
        let first = !path.exists();
        if first {
            write(&path, &true);
        }
        first
    }

    pub fn enter(&self, call: &DriverCall) {
        write(&self.dir.join(DRIVER_CALL), call);
    }

    pub fn exit(&self) {
        let _ = fs::remove_file(self.dir.join(DRIVER_CALL));
    }

    /// 지난 실행이 끝내지 못한 일. 읽으면서 지운다. 정상적으로 끝났으면 `None`.
    pub fn take_unfinished(&self) -> Option<DriverCall> {
        let call = read(&self.dir.join(DRIVER_CALL));
        self.exit();
        call
    }
}

fn check_key(model: &str, device: &str) -> String {
    format!("{model}|{device}")
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = fs::read(path).ok()?;
    serde_json::from_slice(&text).inspect_err(|e| error!("Verbatim", "{}: {e}", path.display())).ok()
}

/// 쓰는 도중에 프로세스가 죽어도 앞의 내용이 남도록 다른 파일에 쓴 뒤 이름을 바꾼다.
fn write(path: &Path, value: &impl Serialize) {
    let text = serde_json::to_vec(value).expect("the value has only string keys");
    let new = path.with_extension("tmp");
    if let Err(e) = fs::write(&new, text).and_then(|()| fs::rename(&new, path)) {
        error!("Verbatim", "could not save {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;
    use verbatim_core::catalog;

    use super::*;

    #[test]
    fn values_survive_a_restart() {
        let dir = tempdir().unwrap();
        let prefs = Prefs::open(dir.path(), "1.0.0");
        let settings = Settings { clean: false, threads: 3, ..prefs.settings() };
        prefs.save_settings(&settings);
        prefs.set_blocked(&[Backend::OpenCl]);
        prefs.save_check("2b-q8_0", "vulkan:A", DeviceCheck::failed("wrong"));
        prefs.enter(&DriverCall::ProbeNpu);
        assert!(prefs.first_notification_request());

        let prefs = Prefs::open(dir.path(), "1.0.0");
        assert_eq!(prefs.settings(), settings);
        assert_eq!(prefs.blocked(), [Backend::OpenCl]);
        assert_eq!(prefs.check(catalog::DEFAULT, "vulkan:A"), Some(DeviceCheck::failed("wrong")));
        assert_eq!(prefs.take_unfinished(), Some(DriverCall::ProbeNpu));
        assert_eq!(prefs.take_unfinished(), None);
        assert!(!prefs.first_notification_request());

        prefs.remove_check(catalog::DEFAULT, "vulkan:A");
        assert_eq!(prefs.check(catalog::DEFAULT, "vulkan:A"), None);
    }

    #[test]
    fn device_checks_belong_to_one_app_version() {
        let dir = tempdir().unwrap();
        Prefs::open(dir.path(), "1.0.0").save_check("2b-q8_0", "npu:QNN", DeviceCheck::default());
        assert!(Prefs::open(dir.path(), "1.0.0").check(catalog::DEFAULT, "npu:QNN").is_some());
        assert!(Prefs::open(dir.path(), "1.0.1").check(catalog::DEFAULT, "npu:QNN").is_none());
    }

    #[test]
    fn settings_of_the_previous_app_are_taken_over() {
        let root = tempdir().unwrap();
        let files = root.path().join("files");
        fs::create_dir_all(&files).unwrap();
        fs::create_dir_all(root.path().join("shared_prefs")).unwrap();
        let xml = r#"<map><string name="model">nano-q8_0</string><int name="threads" value="5" /></map>"#;
        fs::write(root.path().join("shared_prefs/settings.xml"), xml).unwrap();
        let prefs = Prefs::open(&files, "1.0.0");
        assert_eq!((prefs.settings().model, prefs.settings().threads), (catalog::ALIGNER, 5));
        prefs.save_settings(&Settings::default());
        assert_eq!(prefs.settings(), Settings::default());
    }
}
